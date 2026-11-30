#!/usr/bin/env bash
# Loopback HTTP lifecycle without DNS, read-only routes, history and startup diagnostics.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-board-serve.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/tmux-agents" "$tmp/state/tmux-agents/missions/tmux-agents"
cat > "$tmp/bin/tmux" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  show-option) printf 'agents\n' ;;
  show-options) exit 0 ;;
  list-panes) [ ! -f "$SERVE_FAIL" ] && cat "$SERVE_PANES" ;;
  *) exit 1 ;;
esac
STUB
chmod +x "$tmp/bin/tmux"
export PATH="$tmp/bin:$PATH" XDG_STATE_HOME="$tmp/state" SERVE_FAIL="$tmp/fail" SERVE_PANES="$tmp/panes"
: >"$SERVE_PANES"
cd "$tmp/tmux-agents"
python3 - "$here/bin/tmux-agents" "$tmp" <<'PY'
import errno
import fcntl
import http.client
import json
import os
import pty
import re
import select
import socket
import signal
import shlex
import shutil
import struct
import subprocess
import sys
import termios
import time
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

cli, tmp=sys.argv[1],Path(sys.argv[2])
# Real child servers must start even when reverse DNS is unavailable. This
# would fail in HTTPServer.server_bind before the numeric-loopback override.
site=tmp/'python-site';site.mkdir()
(site/'sitecustomize.py').write_text('import socket\ndef unavailable(*args):\n raise RuntimeError("reverse DNS must not be needed")\nsocket.getfqdn = unavailable\n')
os.environ['PYTHONPATH']=str(site)+os.pathsep+os.environ.get('PYTHONPATH','')
os.environ['PYTHONFAULTHANDLER']='1'
missions=tmp/'state/tmux-agents/missions/tmux-agents'
malicious='<script>alert("mission")</script> 汉字 & history'
(missions/'M1.mission').write_text(f'id=M1\ntitle={malicious}\nowner=absent\nstatus=active\ncreated=1\nupdated=2\n')
(missions/'M1.log').write_text(f'1\tclaude-tmux-agents-reviewer\tprogress\t{malicious}\n2\tauthor\tdone\tFull history\n')
(missions/'M2.mission').write_text('id=M2\ntitle=Done\nowner=absent\nstatus=done\ncreated=1\nupdated=2\n')
other=missions.parent/'other';other.mkdir()
(other/'M1.mission').write_text('id=M1\ntitle=Other\nowner=absent\nstatus=active\ncreated=1\nupdated=2\n')
process=subprocess.Popen([cli,'board','--serve','0'],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
try:
 assert select.select([process.stdout],[],[],10)[0], 'server did not announce readiness'
 address=process.stdout.readline().strip()
 assert address.startswith('Mission board: http://127.0.0.1:'), (address,process.poll())
 base=address.split(' ',2)[2]
 def fetch(path):
  with urlopen(base+path,timeout=10) as response:
   return response.read(),response.headers
 port=int(base.rsplit(':',1)[1])
 # Automatic sequence startup reuses the actual board listener without owning it.
 helper=str(Path(cli).with_name('tmux-agents-board-serve.py'))
 ensured=subprocess.run([sys.executable,helper,str(port),'--ensure'],capture_output=True,text=True,timeout=5)
 assert ensured.returncode==0,(ensured.stdout,ensured.stderr)
 assert process.poll() is None,'ensuring a board terminated the existing server'

 # A connected client that sends no HTTP bytes cannot block the next client.
 with socket.create_connection(('127.0.0.1',port),timeout=2) as silent:
  with urlopen(base+'/',timeout=2) as response: assert response.status==200
  assert select.select([silent],[],[],12)[0], 'idle connection did not time out'
  assert silent.recv(1)==b'', 'idle connection was not closed'
 # UDP connect only selects a route; it sends no packet to this reserved address.
 try:
  with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as route:
   route.connect(('192.0.2.1',9)); local_address=route.getsockname()[0]
 except OSError as error:
  print(f'SKIP: non-loopback binding check has no usable local route: {error}')
 else:
  assert not local_address.startswith('127.'), local_address
  try:
   with socket.create_connection((local_address,port),timeout=2): pass
  except ConnectionRefusedError: pass
  else: raise AssertionError(f'board accepts non-loopback connection at {local_address}')
 for host in (f'127.0.0.1:{port}',f'localhost:{port}','board.tail123.ts.net','board.tail123.ts.net:443'):
  with urlopen(Request(base+'/',headers={'Host':host}),timeout=5) as response: assert response.status==200,host
 for host in ('evil.example','board.tail123.ts.net.evil.example','evilts.net','ts.net','user@board.ts.net',f'127.0.0.1:{port+1}'):
  for path in ('/','/board.json'):
   try: urlopen(Request(base+path,headers={'Host':host}),timeout=5)
   except HTTPError as error: assert error.code==403,(host,path,error)
   else: raise AssertionError(f'untrusted Host accepted: {host}')
 for hosts in ([],[f'localhost:{port}',f'127.0.0.1:{port}']):
  connection=http.client.HTTPConnection('127.0.0.1',port,timeout=5)
  try:
   connection.putrequest('GET','/',skip_host=True)
   for host in hosts: connection.putheader('Host',host)
   connection.endheaders()
   assert connection.getresponse().status==403,hosts
  finally: connection.close()
 page,headers=fetch('/')
 assert headers['Content-Type']=='text/html; charset=utf-8'
 assert b'name="viewport"' in page and b'3000' in page
 assert b"node('details')" in page and b'textContent=text' in page
 assert b'id="done-agents"' in page and b"document.querySelector('#done-agents').addEventListener('change',refresh)" in page
 assert b'innerHTML' not in page and malicious.encode() not in page
 assert b'hr{border:0;border-top:1px solid' in page and b'margin:2rem 0' in page
 assert all(f'data-view="{v}"'.encode() in page for v in ('current','running','projects'))
 current=json.loads(fetch('/board.json')[0])
 assert current['projects'][0]['project']=='tmux-agents',current
 mission=next(m for m in current['projects'][0]['missions'] if m['id']=='M1')
 assert mission['title']==malicious and len(mission['log'])==2, mission
 assert mission['entries']==[dict(time=1,author='claude-tmux-agents-reviewer',short_author='reviewer',kind='progress',text=malicious),dict(time=2,author='author',short_author='author',kind='done',text='Full history')],mission
 assert b'grid-template-columns:5rem 6rem minmax(0,1fr)' in page and b'@media(max-width:480px)' in page
 # A completed mission must not import a foreign live pane by owner name.
 done_record=(missions/'M2.mission').read_text()
 (missions/'M2.mission').write_text(done_record.replace('owner=absent','owner=former-owner'))
 pane=['P','%1','former-owner','0','-','working','-','agents-other','progress','/fixture','work:0','-','-','@0','-','','','','','','','0','1','0','-','-','-','-','140','worker']
 fixture=Path(os.environ['SERVE_PANES'])
 fixture.write_text('\t'.join(pane)+'\n')
 done_foreign=json.loads(fetch('/board.json')[0])
 assert done_foreign['projects'][0]['agents']==[],done_foreign
 pane[7]='agents-tmux-agents';fixture.write_text('\t'.join(pane)+'\n')
 done_local=json.loads(fetch('/board.json')[0])
 assert [a['name'] for a in done_local['projects'][0]['agents']]==['former-owner'],done_local
 fixture.write_text('');(missions/'M2.mission').write_text(done_record)

 # Serve the real snapshot for a done tagged parent with two working tagged children.
 nested=[]
 for n,parent,state in [(10,'-','done'),(11,'%10','working'),(12,'%10','working'),(13,'%10','done'),(14,'%13','done')]:
  r=pane.copy(); r[1]=f'%{n}'; r[2]=f'tagged{n}'; r[6]=parent; r[5]=state; r.append('M1'); nested.append(r)
 fixture.write_text('\n'.join('\t'.join(r) for r in nested)+'\n')
 nested_views=[]
 for view in ('current','running','projects'):
  snapshot=json.loads(fetch('/board.json?view='+view)[0])
  project=next(p for p in snapshot['projects'] if p['project']=='tmux-agents')
  parent=next(a for a in project['agents'] if a['pane']=='%10')
  assert {'%11','%12'} <= {a['pane'] for a in parent['children']},parent
  nested_views.append(snapshot)
 fixture.write_text('')

 # Execute the served UI against a minimal DOM, recording text as literal text.
 script=page.decode().split('<script>')[1].split('</script>')[0].split('async function refresh()')[0]
 dom=r'''
const assert=require('assert');
class Element {
 constructor(tag){this.tag=tag;this.children=[];this.textContent='';}
 append(...children){this.children.push(...children);}
 replaceChildren(...children){this.children=children;}
 addEventListener(){}
 set innerHTML(value){throw Error('unsafe HTML');}
}
const target=new Element('main'), doneToggle=new Element('input');
const document={createElement:tag=>new Element(tag),createDocumentFragment:()=>new Element('fragment'),querySelector:selector=>selector==='#done-agents'?doneToggle:target};
Date.now=()=>14402000;
function all(e){return [e,...e.children.flatMap(all)];}
'''
 checks=r'''
assert.equal(relativeTime(2),'4h ago');
for(const data of NESTED_VIEWS){
 render(data);
 const parent=all(target).find(e=>e.tag==='li'&&e.textContent.startsWith('tagged10 ·'));
 assert(parent,all(target).map(e=>e.textContent));
 assert(parent.textContent.includes(' · done'));
 assert.equal(parent.className,'agent-done');
 const children=parent.children.find(e=>e.tag==='ul');
 for(const name of ['tagged11','tagged12'])assert(children.children.some(e=>e.textContent.startsWith(name+' ·')));
 const counts=all(target).filter(e=>/^✓ [0-9]+ done$/.test(e.textContent)).map(e=>e.textContent);
 assert.deepEqual(counts,data.view==='running'?[]:['✓ 2 done']);
}

function agent(name,status='done',children=[],role=''){return {name,status,children,role,kind:'codex',model:'default',activity:'-'};}
const foldedData={projects:[{project:'fold',missions:[],agents:[agent('main','done',[agent('finished','done',[agent('nested')]),agent('parent','done',[agent('active','working')]),agent('idle','idle')],'main'),agent('orphan')]}]};
render(foldedData);
let folded=all(target).map(e=>e.textContent);
assert(folded.includes('✓ 2 done')&&folded.includes('✓ 1 done'),folded);
for(const name of ['main','parent','active','idle'])assert(folded.some(t=>t.startsWith(name+' ·')),folded);
assert(!folded.some(t=>t.startsWith('finished ·')||t.startsWith('nested ·')||t.startsWith('orphan ·')),folded);
doneToggle.checked=true;render(foldedData);
let shown=all(target).map(e=>e.textContent);
for(const name of ['finished','nested','orphan'])assert(shown.some(t=>t.startsWith(name+' ·')),shown);
assert(!shown.includes('✓ 2 done')&&!shown.includes('✓ 1 done'),shown);
doneToggle.checked=false;render(foldedData);
assert(all(target).some(e=>e.textContent==='✓ 2 done'));

// The JSON-selected last report stays visible even below folded ancestors.
const lastReport=agent('latest');lastReport.keep_done=true;lastReport.activity='waiting for user';
const lastData={projects:[{project:'last',missions:[],agents:[agent('older','done',[lastReport]),agent('other')]}]};
render(lastData);
let lastText=all(target).map(e=>e.textContent);
assert(lastText.some(t=>t.startsWith('latest ·')&&t.endsWith('waiting for user')),lastText);
assert(!lastText.some(t=>t.startsWith('older ·')||t.startsWith('other ·')),lastText);
assert(lastText.includes('✓ 2 done'),lastText);
doneToggle.checked=true;render(lastData);
assert(all(target).some(e=>e.textContent.startsWith('older ·')));
doneToggle.checked=false;
lastReport.keep_done=false;render(lastData);
assert(all(target).some(e=>e.textContent==='✓ 3 done'));

render(DONE_FOREIGN);
assert(!all(target).some(e=>e.tag==='li'&&e.textContent.startsWith('former-owner ·')));
render(DONE_LOCAL);
assert(all(target).some(e=>e.tag==='li'&&e.textContent.startsWith('former-owner ·')));
assert(!all(target).filter(e=>e.tag==='article').some(e=>all(e).some(n=>n.tag==='li'&&n.textContent.startsWith('former-owner ·'))));
const tagged=JSON.parse(JSON.stringify(DONE_LOCAL));
tagged.projects[0].agents[0].mission='M1';
tagged.projects[0].agents[0].board_mission='M1';
render(tagged);
assert.equal(all(target).filter(e=>e.tag==='li'&&e.textContent.startsWith('former-owner ·')).length,1);
assert(all(target).filter(e=>e.tag==='article').some(e=>e.children.some(n=>n.tag==='h3'&&n.textContent.startsWith('M1  '))&&all(e).some(n=>n.tag==='li'&&n.textContent.startsWith('former-owner ·'))));
const taggedDone=JSON.parse(JSON.stringify(tagged));
taggedDone.projects[0].agents[0].status='done';
doneToggle.checked=false; render(taggedDone);
const missionArticle=all(target).find(e=>e.tag==='article'&&e.children.some(n=>n.tag==='h3'&&n.textContent.startsWith('M1  ')));
assert(all(missionArticle).some(e=>e.textContent==='✓ 1 done'));
assert(!all(target).some(e=>e.tag==='li'&&e.textContent.startsWith('former-owner ·')));
doneToggle.checked=true; render(taggedDone);
assert.equal(all(target).filter(e=>e.tag==='li'&&e.textContent.startsWith('former-owner ·')).length,1);
doneToggle.checked=false;
render(DATA);
const nodes=all(target);
assert(nodes.some(e=>e.tag==='time'&&e.textContent==='4h ago'&&e.title&&e.dateTime==='1970-01-01T00:00:02.000Z'));
assert(nodes.some(e=>e.className==='entry-text'&&e.textContent===MALICIOUS));
assert(nodes.some(e=>e.textContent==='✓ done'));
assert(nodes.some(e=>e.className==='author'&&e.textContent==='author'));
assert(nodes.some(e=>e.className==='author'&&e.textContent==='reviewer'));
assert(!nodes.some(e=>e.className==='author'&&e.textContent==='agents-reviewer'));
assert(!nodes.some(e=>e.tag==='script'||e.tag==='pre'));
assert(!nodes.some(e=>e.tag==='hr'));
for(const view of ['running','projects']){
 for(const expanded of [false,true]){
  target.checked=expanded;
  render({view,projects:[DATA.projects[0],{project:'other',missions:[],agents:[]},DATA.projects[0]]});
  assert.deepEqual(target.children[0].children.map(e=>e.tag),['section','hr','section','hr','section']);
 }
}
render(DATA);

const articles=nodes.filter(e=>e.tag==='article');
assert(articles.some(e=>all(e).some(n=>n.tag==='details')));
assert(articles.some(e=>!all(e).some(n=>n.tag==='details')&&all(e).some(n=>n.textContent==='No history yet.')));
assert(nodes.some(e=>e.className==='meta'&&e.textContent.includes('updated ')&&e.children.some(c=>c.tag==='time')));
render({view:'running',projects:[]});
assert(all(target).some(e=>e.textContent==='Nothing running right now'));
'''
 node=shutil.which('node')
 if node is None:
  print('SKIP: board web DOM rendering check needs Node.js; HTTP and JSON checks still run')
 else:
  subprocess.run([node,'-e',dom+script+'\nconst DATA='+json.dumps(current)+';const MALICIOUS='+json.dumps(malicious)+';const DONE_FOREIGN='+json.dumps(done_foreign)+';const DONE_LOCAL='+json.dumps(done_local)+';const NESTED_VIEWS='+json.dumps(nested_views)+';'+checks],check=True)
 # Like terminal labels, ambiguous short author names stay fully qualified.
 log=missions/'M1.log'; saved_log=log.read_text()
 log.write_text(saved_log+'3\tcodex-tmux-agents-reviewer\tprogress\tAnother reviewer\n')
 ambiguous=next(m for m in json.loads(fetch('/board.json')[0])['projects'][0]['missions'] if m['id']=='M1')
 assert [e['short_author'] for e in ambiguous['entries']]==['claude-tmux-agents-reviewer','author','codex-tmux-agents-reviewer'],ambiguous
 log.write_text(saved_log)
 running=json.loads(fetch('/board.json?view=running')[0])
 assert running['projects']==[],running
 assert len(json.loads(fetch('/board.json?view=projects')[0])['projects'])==2
 for path,method,code in [('/missing','GET',404),('/board.json?view=invalid','GET',400),('/board.json','POST',501),('/','DELETE',501)]:
  try: urlopen(Request(base+path,method=method),timeout=10)
  except HTTPError as error: assert error.code==code,(path,error)
  else: raise AssertionError((method,path,'was accepted'))
 Path(os.environ['SERVE_FAIL']).touch()
 try: fetch('/board.json')
 except HTTPError as error: assert error.code==503,error
 else: raise AssertionError('snapshot failure returned success')
 Path(os.environ['SERVE_FAIL']).unlink()
 assert json.loads(fetch('/board.json')[0])['view']=='current'
finally:
 process.terminate()
 process.communicate(timeout=5)
for args in [('--serve','--running'),('--projects','--serve'),('--serve','--all'),('--serve','--log','0'),('--log','2','--serve'),('--serve','invalid'),('--serve','65536'),('--serve','-1'),('--serve','--watch','--json'),('--watch','--serve','--log','0'),('--serve','--json'),('--json','--watch')]:
 assert subprocess.run([cli,'board',*args],capture_output=True,timeout=5).returncode!=0,args
# Observe the actual Python server PID through an executable boundary. The
# process is still the real HTTP server, while tmux remains the fixture above.
python=tmp/'bin/python3'
# Gate Python startup on a test-owned FIFO. The PID marker proves the FIFO
# writer opened; releasing the gate is an event, not a guessed startup sleep.
python.write_text('#!/bin/sh\nprintf "%s\\n" "$$" >"$SERVE_PID"\n'
                  'IFS= read -r go <"$SERVE_GATE"\n'
                  'exec '+shlex.quote(sys.executable)+' "$@"\n')
python.chmod(0o755)
stty=tmp/'bin/stty'
stty.write_text('#!/bin/sh\nif [ "${WATCH_ERROR:-}" = 1 ]; then echo "fixture terminal failure" >&2; exit 1; fi\nexec '+shlex.quote(shutil.which('stty'))+' "$@"\n')
stty.chmod(0o755)

def gone(pid):
 try: os.kill(pid,0)
 except ProcessLookupError: return True
 return False

def startup_diagnostics(child, pid_file):
 # Capture the blocked state before SIGABRT changes it. Diagnostic failures
 # must not hide the original assertion; every external probe has a bound.
 def probe(command, display=True):
  print('diagnostic: '+shlex.join(command),file=sys.stderr,flush=True)
  try:
   result=subprocess.run(command,capture_output=True,text=True,timeout=5)
   if display or result.returncode: print(result.stdout+result.stderr,file=sys.stderr,flush=True)
   return result.stdout
  except (OSError,subprocess.TimeoutExpired) as error:
   print(f'diagnostic failed: {error}',file=sys.stderr,flush=True)
   return ''
 snapshot=probe(['ps','-axo','pid,ppid,pgid,stat,wchan,command'],display=False)
 rows=[]
 for line in snapshot.splitlines():
  fields=line.split(None,2)
  if len(fields)==3 and fields[0].isdigit() and fields[1].isdigit():
   rows.append((int(fields[0]),int(fields[1]),line))
 descendants={child.pid}
 while True:
  expanded=descendants|{pid for pid,parent,_ in rows if parent in descendants}
  if expanded==descendants: break
  descendants=expanded
 print('board process tree (pid,ppid,pgid,stat,wchan,command):',file=sys.stderr)
 for pid,_,line in rows:
  if pid in descendants: print(line,file=sys.stderr)
 fifos=list(tmp.glob('tmux-agents-board-projects.*.ready'))
 if shutil.which('lsof') and fifos: probe(['lsof',*[str(path) for path in fifos]])
 # Hold error files open across the board's EXIT cleanup, which unlinks them
 # as soon as the aborted server closes the readiness FIFO.
 errors=[]
 for path in tmp.glob('tmux-agents-board-projects.*.error'):
  try: errors.append((path,path.open()))
  except OSError as error: print(f'{path}: {error}',file=sys.stderr)
 try:
  try:
   server_pid=int(pid_file.read_text())
   os.kill(server_pid,signal.SIGABRT)
  except (OSError,ValueError) as error:
   print(f'cannot abort server: {error}',file=sys.stderr)
  # communicate drains stderr while waiting, including a stack copied by the
  # board itself. It also bounds a server that remains blocked after SIGABRT.
  try:
   _,stderr=child.communicate(timeout=5)
   print(f'board stderr: {stderr!r}',file=sys.stderr)
  except subprocess.TimeoutExpired as error:
   print(f'board still running after SIGABRT; stderr: {error.stderr!r}',file=sys.stderr)
  for path,stream in errors:
   print(f'{path}:\n{stream.read()}',file=sys.stderr,flush=True)
 finally:
  for _,stream in errors: stream.close()

def watch(args, stop='q', width=120, conflict=False, terminal_error=False, expected_view='current', expected_all=False, startup_signal=None):
 master,slave=pty.openpty()
 fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',30,width,0,0))
 def terminal():
  os.setsid()
  # Startup cancellation needs no controlling terminal. Otherwise session
  # leader exit sends HUP to the child and can conceal missing server cleanup.
  if not startup_signal: fcntl.ioctl(0,termios.TIOCSCTTY,0)
 pid_file=tmp/'server.pid'
 pid_file.unlink(missing_ok=True)
 cleanup_file=tmp/'server.cleanup'
 cleanup_file.unlink(missing_ok=True)
 env=dict(os.environ, TMPDIR=str(tmp), SERVE_PID=str(pid_file), SERVE_CLEANUP=str(cleanup_file), NO_COLOR='1', TMUX_AGENTS_PREFIX='agents')
 if terminal_error: env['WATCH_ERROR']='1'
 gate=tmp/'startup-gate'
 gate.unlink(missing_ok=True);os.mkfifo(gate)
 gate_write=os.open(gate,os.O_RDWR)
 env['SERVE_GATE']=str(gate)
 command=[cli,'board',*args]
 if startup_signal:
  # Inject at the fork/assignment boundary in a private script copy so
  # startup cancellation never depends on scheduler timing.
  fixture=tmp/'signal-bin'
  if not fixture.exists(): shutil.copytree(Path(cli).parent,fixture)
  source=Path(cli).with_name('tmux-agents-board').read_text()
  # Record explicit server termination as well as its disappearance: the OS
  # can reap a child on parent exit, masking omitted application cleanup.
  source=source.replace('set -euo pipefail', """set -euo pipefail
kill() {
  case "$1" in -HUP|-TERM|-INT) ;; *) printf '%s\\n' "$*" >>"$SERVE_CLEANUP" ;; esac
  builtin kill "$@"
}""",1)
  injection='printf "%s\\n" "$!" >"$SERVE_PID"\n    kill -'+startup_signal+' "$$"\n'
  (fixture/'tmux-agents-board').write_text(source.replace('    serve_pid=$!',injection+'    serve_pid=$!',1))
  command=[str(fixture/'tmux-agents-board'),*args]
 child=subprocess.Popen(command,stdin=slave,stdout=slave,stderr=subprocess.PIPE,env=env,preexec_fn=terminal)
 os.close(slave)
 data=b''
 server_pid=None
 try:
  # 30s is a failure bound for hosted-runner startup, not a required delay.
  # Track entry into Python separately from first paint so failures name the
  # blocked stage. Normal runs advance immediately on their observable event.
  deadline=time.monotonic()+30
  while (not pid_file.exists() or not pid_file.read_text().strip()) and child.poll() is None and time.monotonic()<deadline:
   select.select([],[],[],.05)
  assert pid_file.exists(), ('server wrapper not reached',args,child.poll(),data)
  if startup_signal:
   # Drain and close the PTY before wait, as in the normal shutdown cases.
   # macOS may wait for terminal output to drain when its session leader exits.
   deadline=time.monotonic()+8
   while b'\x1b[?25h' not in data and time.monotonic()<deadline:
    if select.select([master],[],[],.1)[0]: data+=os.read(master,65536)
   assert b'\x1b[?25h' in data,(startup_signal,data)
   server_pid=int(pid_file.read_text())
   assert cleanup_file.exists() and str(server_pid) in cleanup_file.read_text().split(), ('server termination omitted',startup_signal,server_pid)
   # Check before closing the PTY: its HUP could otherwise hide an orphan.
   assert gone(server_pid),f'orphan before PID assignment: {server_pid}'
   os.close(master);master=None
   code=child.wait(timeout=8)
   assert code==128+getattr(signal,'SIG'+startup_signal),(startup_signal,code)
   return
  assert not select.select([master],[],[],0)[0], 'watch painted before server readiness'
  os.write(gate_write,b'go\n')
  if conflict or terminal_error:
   deadline=time.monotonic()+8
   while b'\x1b[?25h' not in data and time.monotonic()<deadline:
    if select.select([master],[],[],.1)[0]:
     try: data+=os.read(master,65536)
     except OSError as error:
      if error.errno==errno.EIO: break
      raise
   os.close(master);master=None
   code=child.wait(timeout=8)
   errors=child.stderr.read()
   assert code!=0,(code,data,errors)
   if conflict:
    assert b'Address already in use' in errors,errors
    assert b'\x1b[?25l' not in data and b'\x1b[2J' not in data,data
   else: assert b'fixture terminal failure' in errors,errors
  else:
   deadline=time.monotonic()+30
   while b'\x1b[J' not in data and time.monotonic()<deadline:
    if select.select([master],[],[],.1)[0]: data+=os.read(master,65536)
    assert child.poll() is None,(child.returncode,data,child.stderr.read()) if child.poll() is not None else data
   if b'\x1b[J' not in data: startup_diagnostics(child,pid_file)
   assert b'\x1b[J' in data,('server wrapper reached; no complete frame after gate release',args,child.poll(),pid_file.read_text(),data)
   plain=re.sub(rb'\x1b\[[0-9;?]*[a-zA-Z]',b'',data).decode()
   footer=next(line for line in plain.splitlines() if line.startswith('serve '))
   assert len(footer)<=width,(width,footer)
   address=re.match(r'serve (127\.0\.0\.1:[0-9]+)',footer)
   assert address,footer
   base='http://'+address[1]
   assert int(address[1].rsplit(':',1)[1])>0,address[1]
   with urlopen(base+'/board.json',timeout=5) as response:
    web=json.load(response)
    assert web['view']=='current',web
   with urlopen(base+'/board.json?view=projects',timeout=5) as response:
    assert len(json.load(response)['projects'])==2
   assert ('Earlier done 6' in plain)==(expected_view!='running'),plain
   assert ('Other' in plain)==(expected_view=='projects'),plain
   if expected_view=='running': assert 'Nothing running right now' in plain,plain
   assert bool(re.search(r'M3 +Earlier done 3',plain))==expected_all,plain
   server_pid=int(pid_file.read_text())
   assert not gone(server_pid),server_pid
   if stop=='q': os.write(master,b'q')
   elif stop=='close':
    os.close(master);master=None
   else: child.send_signal(stop)
   if master is not None:
    deadline=time.monotonic()+8
    while b'\x1b[?25h' not in data and time.monotonic()<deadline:
     if select.select([master],[],[],.1)[0]:
      try: data+=os.read(master,65536)
      except OSError as error:
       if error.errno==errno.EIO: break
       raise
    assert b'\x1b[?25h' in data,data
    os.close(master);master=None
   code=child.wait(timeout=8)
   if stop=='close': assert code!=0,(stop,code,data)
   else: assert code==(0 if stop=='q' else 128+stop),(stop,code,data,child.stderr.read())
  server_pid=server_pid or int(pid_file.read_text())
  assert gone(server_pid),f'orphan Python server {server_pid} after {stop}: {data!r}'
 finally:
  if gate_write is not None: os.close(gate_write)
  if master is not None: os.close(master);master=None
  if child.poll() is None: child.kill();child.wait(timeout=5)
  if server_pid is None and pid_file.exists(): server_pid=int(pid_file.read_text())
  if server_pid and not gone(server_pid): os.kill(server_pid,signal.SIGKILL)
  child.stderr.close()

for n in range(3,7):
 (missions/f'M{n}.mission').write_text(f'id=M{n}\ntitle=Earlier done {n}\nowner=absent\nstatus=done\ncreated=1\nupdated={n}\n')
for startup_signal in ('HUP','TERM','INT'):
 watch(['--watch','1','--serve','0'],startup_signal=startup_signal)
watch(['--watch','1','--serve','0'])
watch(['--serve','0','--watch','1','--running'],stop=signal.SIGTERM,expected_view='running')
watch(['--watch','1','--projects','--serve','0'],stop=signal.SIGHUP,expected_view='projects')
watch(['--all','--serve','0','--watch','1'],stop=signal.SIGINT,expected_all=True)
watch(['--watch','1','--serve','0'],width=28)
watch(['--serve','0','--watch','1'],stop='close')
watch(['--watch','--serve','0'],terminal_error=True)
with socket.socket() as occupied:
 occupied.bind(('127.0.0.1',0));occupied.listen()
 watch(['--serve',str(occupied.getsockname()[1]),'--watch'],conflict=True)
print('PASS: board serve routes, views, readiness gate, startup signals, footer and q/INT/TERM/HUP/error server cleanup')
PY
