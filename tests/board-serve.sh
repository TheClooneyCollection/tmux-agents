#!/usr/bin/env bash
# Loopback HTTP lifecycle without DNS, read-only routes, history and startup diagnostics.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-board-serve.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/tmux-agents" "$tmp/state/tmux-agents/missions/tmux-agents"
cat > "$tmp/bin/tmux" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  show-option) printf 'agents\n' ;;
  show-options)
    for arg in "$@"; do
      case "$arg" in
        board-hidden:p*) label="${arg%:*}"; printf '%s:%%%s\n' "$label" "${label#board-hidden:p}" ;;
        board-hidden:w*) label="${arg%:*}"; printf '%s:@%s\n' "$label" "${label#board-hidden:w}" ;;
      esac
    done ;;
  list-panes) [ ! -f "$SERVE_FAIL" ] && cat "$SERVE_PANES" ;;
  *) exit 1 ;;
esac
STUB
chmod +x "$tmp/bin/tmux"
# Exercise the tmux snapshot stub even when CI clears the caller identity.
export TMUX="$tmp/board-serve,1,0" TMUX_PANE=%0
export PATH="$tmp/bin:$PATH" XDG_STATE_HOME="$tmp/state" SERVE_FAIL="$tmp/fail" SERVE_PANES="$tmp/panes" TMUX_AGENTS_BOARD_CACHE_SECS=0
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
 # The Rust leg runs the server unit on the binary; the bash leg has no build.
 if os.environ.get('TMUX_AGENTS_IMPL')=='rust': ensure=[os.environ['TMUX_AGENTS_RS'],'board-serve']
 else: ensure=[sys.executable,helper]
 ensured=subprocess.run([*ensure,str(port),'--ensure'],capture_output=True,text=True,timeout=5)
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
 # Report dots differ from diamonds and accept hover for their entry title.
 report_style=re.search(rb'\.mark\.report\{([^}]+)\}',page).group(1)
 assert b'border-radius:50%' in report_style and b'pointer-events:auto' in report_style
 assert b'rotate(' not in report_style
 styles=[re.search(rb'\.history\.people \.'+kind+rb' \.entry-body\{([^}]+)\}',page).group(1) for kind in (b'report',b'request',b'note',b'status',b'spawn')]
 assert len(set(styles))==5
 assert b'name="viewport"' in page and b'3000' in page
 assert b'id="load-state" class="loading" role="status">Loading missions...</p>' in page
 assert b'@media(prefers-reduced-motion:reduce){.loading::before{animation:none}}' in page
 assert b"node('details')" in page and b'textContent=text' in page
 assert b'id="done-agents"' in page and b"document.querySelector('#done-agents').addEventListener('change',redraw)" in page
 assert b'innerHTML' not in page and malicious.encode() not in page
 assert b'hr{border:0;border-top:1px solid' in page and b'margin:2rem 0' in page
 assert all(f'data-view="{v}"'.encode() in page for v in ('project','running','all'))
 current=json.loads(fetch('/board.json')[0])
 assert current['projects'][0]['project']=='tmux-agents',current
 mission=next(m for m in current['projects'][0]['missions'] if m['id']=='M1')
 assert mission['title']==malicious and len(mission['log'])==2, mission
 assert mission['entries']==[dict(time=1,author='claude-tmux-agents-reviewer',short_author='reviewer',kind='progress',text=malicious),dict(time=2,author='author',short_author='author',kind='done',text='Full history')],mission
 assert b'grid-template-columns:5rem minmax(0,1fr)' in page and b'@media(max-width:480px)' in page
 # Project picker requests match names as data, never as paths or CLI flags.
 from urllib.parse import urlencode
 for view in ('current','running','projects','project'):
  data=json.loads(fetch('/board.json?'+urlencode(dict(view=view,project='other')))[0])
  assert data['start_project']=='tmux-agents',data
  assert data['project_index']==[dict(project='other',active=1,needs_you=0),dict(project='tmux-agents',active=1,needs_you=0)],data
  if view=='project': assert data['known'] and [p['project'] for p in data['projects']]==['other'],data
 for name in ('unknown','../other','other/','--projects','/tmp','x'*200):
  data=json.loads(fetch('/board.json?'+urlencode(dict(view='project',project=name)))[0])
  assert data['projects']==[] and data['known'] is False,(name,data)
 for name in ('','x'*201,'a\nb','a\x00b','a\x7fb','a\x85b'):
  try: fetch('/board.json?'+urlencode(dict(view='project',project=name)))
  except HTTPError as error: assert error.code==400 and json.loads(error.read())==dict(error='invalid project'),(name,error)
  else: raise AssertionError(('invalid project accepted',name))
 empty=missions.parent/'empty';empty.mkdir()
 data=json.loads(fetch('/board.json?view=project&project=empty')[0])
 assert data['known'] and data['projects'][0]['missions']==[] and data['projects_without_missions']==1,data
 empty.rmdir()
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

 # Execute the actual page script with a small DOM and explicit snapshot/clock inputs.
 script=page.decode().split('<script>')[1].split('</script>')[0]
 dom=r'''
const assert=require('assert');
class Element {
 constructor(tag){this.tag=tag;this.children=[];this.textContent='';this.dataset={};this.style={setProperty(key,value){this[key]=value;}};this.events={};this.attrs={};this.scrollTop=0;this.isConnected=true;}
 append(...children){this.children.push(...children);}
 replaceChildren(...children){this.children=children;}
 addEventListener(name,fn){this.events[name]=fn;}
 setAttribute(name,value){this.attrs[name]=value;}
 querySelectorAll(selector){return all(this).filter(e=>(selector.startsWith('.')&&e.className?.split(' ').includes(selector.slice(1)))||(selector==='[aria-checked=true]'&&e.attrs['aria-checked']==='true')||(selector==='[data-mission]'&&e.dataset.mission)||(selector==='[data-agent]'&&e.dataset.agent)||(selector==='[data-person]'&&e.dataset.person)||(selector==='[data-clear-person]'&&e.dataset.clearPerson)||selector==='details'&&e.tag==='details');}
 focus(){document.activeElement=this;}
 showModal(){this.open=true;}
 close(){this.open=false;setImmediate(()=>this.events.close?.());}
 querySelector(s){return this.querySelectorAll(s)[0];}
 getBoundingClientRect(){return {left:0,right:360,top:0,bottom:40,width:360};}
 closest(s){return s.split(',').some(v=>v==='#'+this.tag)?this:null;}
 set innerHTML(value){throw Error('unsafe HTML');}
}
function all(e){return [e,...e.children.flatMap(all)];}
function texts(e){return all(e).map(e=>e.textContent);}
const elements=new Map(['load-state','picker','pick','controls','avatar-legend','board','status','dossier','dossier-body','dossier-label','theme','all','done-agents','close-dossier','agent-info','agent-identity','close-agent-info'].map(id=>[id,new Element(id)]));
elements.get('load-state').textContent='Loading missions...';
elements.get('dossier').append(elements.get('dossier-body'));
const modes=['list','lanes','timeline'].map(mode=>{const b=new Element('button');b.dataset.mode=mode;return b;});
const scopes=['project','running','all'].map(view=>{const b=view==='project'?elements.get('pick'):new Element('button');b.dataset.view=view;return b;});
for(const cls of ['pname','pdot']){const e=new Element('span');e.className=cls;elements.get('pick').append(e);}
const document={events:{},addEventListener(n,fn){this.events[n]=fn;},createElement:tag=>new Element(tag),createDocumentFragment:()=>new Element('fragment'),querySelector:s=>elements.get(s.slice(1)),querySelectorAll:s=>s==='[data-mode]'?modes:scopes,documentElement:new Element('html'),body:new Element('body')};
const target=elements.get('board'),doneToggle=elements.get('done-agents');
const memory=new Map([['board-view','lanes']]);
const localStorage={getItem:k=>memory.get(k),setItem:(k,v)=>memory.set(k,v)};
const location={href:'http://localhost/?view=timeline'};
const navigation=[];const window={events:{},scrollY:240,scrollTo(x,y){this.scrollY=y;},history:{replaceState(a,b,url){navigation.push('replace');location.href=String(url);},pushState(a,b,url){navigation.push('push');location.href=String(url);}},addEventListener(n,fn){this.events[n]=fn;}};
const media={matches:true,addEventListener(){}};
const matchMedia=()=>media;
let responseData={view:'current',projects:[],start_project:'tmux-agents',project_index:[]}, failFetch=false;
let firstReject;
const firstResponse=new Promise((resolve,reject)=>{firstReject=reject;});
const liveFetch=async()=>{if(failFetch)throw Error('offline');return {ok:true,json:async()=>responseData};};
let fetch=()=>firstResponse;
let poll;
const setInterval=(fn,ms)=>{assert.equal(ms,3000);poll=fn;};
const timers=new Map();let timerId=0;
const setTimeout=(fn,ms)=>{timers.set(++timerId,{fn,ms});return timerId;};
const clearTimeout=id=>timers.delete(id);
const advanceSlowRefresh=()=>{for(const {fn,ms} of timers.values()){assert.equal(ms,800);fn();}};
Date.now=()=>14402000;
'''
 checks=r'''
(async()=>{
// First visit stays legible while pending, then recovers on the ordinary poll.
const loading=elements.get('load-state'),refreshStatus=elements.get('status');
assert.equal(loading.hidden,false);assert.equal(loading.textContent,'Loading missions...');
assert.equal(loading.className,'loading');
firstReject(Error('offline'));await new Promise(resolve=>setImmediate(resolve));
assert.equal(loading.className,'');assert(loading.textContent.includes('Could not load missions; retrying'));
const firstError=loading.textContent;
let retryReject;fetch=()=>new Promise((resolve,reject)=>{retryReject=reject;});
const retry=poll();assert.equal(loading.textContent,firstError);assert.equal(loading.className,'loading');
retryReject(Error('still offline'));await retry;
assert.equal(loading.textContent,firstError);assert.equal(loading.className,'');
fetch=liveFetch;await poll();
await new Promise(resolve=>setImmediate(resolve));
assert.equal(loading.hidden,true);assert.equal(timers.size,0);
assert.equal(modes[2].attrs['aria-pressed'],'true'); // URL wins over storage.
assert.equal(location.href,'http://localhost/?scope=project&project=tmux-agents&mode=timeline');assert.deepEqual(navigation,['replace']);
assert.equal(document.documentElement.dataset.theme,'dark');
elements.get('theme').value='light';elements.get('theme').events.change();
assert.equal(document.documentElement.dataset.theme,'light');assert.equal(memory.get('board-theme'),'light');
assert.equal(relativeTime(2),'4h ago');
for(const helpers of [0,2,3])for(const theme of ['light','dark']){
 document.documentElement.dataset.theme=theme;
 const a={name:'interface',role:'interface',status:'idle',helpers,helper_limit:2};
 const chip=agentChip(a),label=`(${helpers}/2 agents)${helpers>=2?' full':''}`;
 assert(texts(chip).includes(label),texts(chip));
 assert(all(chip).some(e=>e.className==='helper-usage'+(helpers>=2?' full':'')));
 assert(texts(agents([a])).some(t=>t.includes('interface '+label)));
}

for(const label of ['Main','Designer','Interface','Worker','Reviewer','Runner','Researcher','Role not recorded','Green dot: working now','Red ring: needs you','Dashed: done or historical'])assert(texts(elements.get('avatar-legend')).includes(label));
function agent(name,status='done',children=[],role=''){return {name,status,children,role,kind:'codex',model:'default',activity:'-'};}
for(const data of NESTED_VIEWS){
 const tree=agents(data.projects.flatMap(p=>p.agents)),parent=all(tree).find(e=>e.tag==='li'&&e.textContent.startsWith('tagged10 ·'));
 assert(parent,texts(tree));assert(parent.textContent.includes(' · done'));
 for(const name of ['tagged11','tagged12'])assert(all(parent).some(e=>e.textContent.startsWith(name+' ·')));
 const counts=texts(tree).filter(t=>/^✓ [0-9]+ done$/.test(t));assert.deepEqual(counts,data.view==='running'?[]:['✓ 2 done']);
}
const folded=[agent('main','done',[agent('finished','done',[agent('nested')]),agent('parent','done',[agent('active','working')]),agent('idle','idle')],'main'),agent('orphan')];
let foldedText=texts(agents(folded));assert(foldedText.includes('✓ 2 done')&&foldedText.includes('✓ 1 done'));
for(const name of ['main','parent','active','idle'])assert(foldedText.some(t=>t.startsWith(name+' ·')));
for(const name of ['finished','nested','orphan'])assert(!foldedText.some(t=>t.startsWith(name+' ·')));
doneToggle.checked=true;for(const name of ['finished','nested','orphan'])assert(texts(agents(folded)).some(t=>t.startsWith(name+' ·')));doneToggle.checked=false;
const latest=agent('latest');latest.keep_done=true;latest.activity='waiting for user';
const last=[agent('older','done',[latest]),agent('other')];
assert(texts(agents(last)).some(t=>t.startsWith('latest ·')&&t.endsWith('waiting for user')));
assert(texts(agents(last)).includes('✓ 2 done'));latest.keep_done=false;assert(texts(agents(last)).includes('✓ 3 done'));
const project=DATA.projects[0],base=project.missions.find(m=>m.id==='M1');
const active={...base,id:'M85-1',title:'Build the board',status:'active',goal:'Make progress legible',needs_you:true,ask:MALICIOUS,entries:[{author:'worker',time:1,kind:'progress',text:MALICIOUS},{author:'reviewer',time:2,kind:'progress',text:'Reviewed'}],branch:'feat/views',worktree:'/tmp/views',docs:[{path:'docs/decision.md',source:'set'}],commits:[{sha:'abc1234',subject:'Add views',time:2}],crew:[{name:'worker',short:'worker',role:'worker',kind:'codex',status:'working',first:1,last:2,activity:'Built views'},{name:'reviewer',short:'reviewer',role:'reviewer',status:'done',first:1,last:2,activity:'Reviewed'}]};
const ready={...base,id:'M11',title:'Ready mission',status:'plan-ready',needs_you:false,crew:[],entries:[]};
const old={...base,id:'M12',title:'Old completion',crew:[],status:'done',done_time:1,updated:1};
// Use a fixed modern day for the done-today rule.
Date.now=()=>new Date().setHours(12,0,0,0);
const today={...old,id:'M13',title:'Today completion',done_time:Date.now()/1000};
const fixture={view:'current',projects:[{...project,missions:[active,ready,old,today]}]};
for(const button of modes){
 button.events.click();responseData=fixture;await refresh();
 assert.equal(button.attrs['aria-pressed'],'true');assert.equal(new URL(location.href).searchParams.get('mode'),button.dataset.mode);assert.equal(memory.get('board-view'),button.dataset.mode);
 const visible=texts(target);assert(visible.includes(MALICIOUS));assert(visible.includes('Build the board'));assert(visible.includes('Today completion'));assert(!visible.includes('Old completion'));
 assert(!all(target).some(e=>e.tag==='script'));
 const open=all(target).find(e=>e.dataset.mission&&e.textContent==='Build the board');open.events.click();
 assert(elements.get('dossier').open);let dossier=texts(elements.get('dossier-body'));
 for(const text of ['Make progress legible','feat/views','/tmp/views','Team','worker','reviewer','Timeline','Docs','Commits','docs/decision.md','Add views'])assert(dossier.includes(text),text);
 assert(dossier.includes(MALICIOUS));assert(dossier.includes('Reviewed')); // Dossier keeps full historical crew.
 elements.get('dossier').scrollTop=160;window.scrollY=280;
 responseData={...fixture,projects:[{...fixture.projects[0],missions:[{...active,goal:'Updated goal'},ready,old,today]}]};await refresh();
 assert(elements.get('dossier').open);assert.equal(elements.get('dossier').scrollTop,160);assert.equal(window.scrollY,280);assert(texts(elements.get('dossier-body')).includes('Updated goal'));
 failFetch=true;await refresh();assert(texts(elements.get('dossier-body')).includes('Updated goal'));assert(elements.get('status').textContent.startsWith('Refresh failed'));failFetch=false;
 elements.get('close-dossier').events.click();await new Promise(resolve=>setImmediate(resolve));assert(!elements.get('dossier').open);assert(document.activeElement.dataset.mission);
 elements.get('all').checked=true;elements.get('all').events.change();assert(texts(target).includes('Old completion'));elements.get('all').checked=false;elements.get('all').events.change();
 if(button.dataset.mode==='lanes'){const lanes=all(target).filter(e=>e.className?.startsWith('lane lane-'));assert(texts(lanes[0]).includes('Build the board'));assert.equal(lanes[0].className,'lane lane-needs');assert(texts(lanes[0]).includes('Needs you · 1'));assert(!texts(lanes[0]).includes('Nothing needs you right now'));assert(texts(lanes[2]).includes('Ready mission'));assert(texts(lanes[3]).includes('Today completion'));}
 if(button.dataset.mode==='timeline'){assert(!all(target).some(e=>e.className==='agent-name'&&e.textContent==='reviewer'));doneToggle.checked=true;doneToggle.events.change();assert(all(target).some(e=>e.className==='agent-name'&&e.textContent==='reviewer'));doneToggle.checked=false;doneToggle.events.change();}
}
// The banner totals the same requests that each project's lane displays.
modes[1].events.click();
const pendingAgent={name:'solo',status:'permission',activity:'Approve access'};
for(const [missions,agents,label,request] of [
 [[],[pendingAgent],'0 missions','Approve access'],
 [[{...old,needs_you:false}],[pendingAgent],'0 missions','Approve access'],
 [[ready],[pendingAgent],'1 mission','Approve access'],
 [[ready,{...old,needs_you:true}],[],'2 missions','Old completion'],
 [[{...active,crew:[{name:'solo',status:'needs you'}]}],[{...pendingAgent,status:'needs you'}],'1 mission','Build the board']
]){
 render({...fixture,projects:[{...project,missions,agents}]});
 const lane=all(target).find(e=>e.className==='lane lane-needs');
 assert.equal(texts(target).filter(t=>t==='Needs you · 1').length,2,label);
 assert(lane&&texts(lane).includes(request),request);
 assert(texts(target).includes(label),label);
}
render({...fixture,projects:[{...project,missions:[active],agents:[]},{project:'second',missions:[ready],agents:[pendingAgent]}]});
assert(texts(target).includes('Needs you · 2'));
assert.equal(texts(target).filter(t=>t==='Needs you · 1').length,2);
assert(texts(pickerRows([{project:'second',active:2,needs_you:2}])).includes('2 need you'));
const loneHelper={name:'lead',helpers:1,helper_limit:1};
assert(texts(agentChip(loneHelper)).includes('(1/1 agent) full'));
assert(texts(agents([loneHelper])).some(t=>t.includes('(1/1 agent) full')));
// Clearing attention returns the needs lane to neutral without hiding its heading.
modes[1].events.click();
responseData={...fixture,projects:[{...fixture.projects[0],missions:[{...active,needs_you:false},ready,today]}]};await refresh();
const emptyNeeds=all(target).find(e=>e.className==='lane lane-needs lane-empty');
assert(emptyNeeds);assert(texts(emptyNeeds).includes('Needs you · 0'));assert(texts(emptyNeeds).includes('Nothing needs you right now'));
assert(!texts(emptyNeeds).includes('Build the board'));
responseData=fixture;await refresh();assert(all(target).some(e=>e.className==='lane lane-needs'));
// A reader expands today's completed group and older work independently per project.
modes[0].events.click();responseData=fixture;await refresh();
let doneGroup=all(target).find(e=>e.dataset.fold==='done:'+project.project);
assert(doneGroup&&!doneGroup.open);doneGroup.open=true;await refresh(); // Refresh can precede the browser’s asynchronous toggle event.
assert(all(target).find(e=>e.dataset.fold==='done:'+project.project).open);
let earlier=all(target).find(e=>e.className==='earlier-toggle');assert.equal(earlier.textContent,'+ 1 earlier done');earlier.events.click();
assert(texts(target).includes('Old completion'));await refresh();assert(texts(target).includes('Old completion'));
all(target).find(e=>e.className==='earlier-toggle').events.click();assert(!texts(target).includes('Old completion'));
// Avatar taps show identity rather than forcing a mission open; role tokens agree everywhere.
const portrait=all(target).find(e=>e.dataset.agent==='worker');portrait.events.click();
assert(!elements.get('agent-info').hidden);assert(elements.get('agent-identity').textContent.includes('worker · worker · codex · working'));
assert(all(portrait).some(e=>e.className?.includes('working')));elements.get('close-agent-info').events.click();assert(elements.get('agent-info').hidden);
const waitingPortrait=avatar({...active.crew[0],status:'needs you'});assert(all(waitingPortrait).some(e=>e.className?.includes('needs-you')));
// Legacy names infer roles; explicit roles win and unrecognizable names stay neutral.
for(const [name,role,initial] of [['worker-m25','worker','👷'],['codex-project-m52-worker-2','worker','👷'],['reviewer-m25','reviewer','👓'],['runner-m25','runner','🏃'],['designer-m25','designer','🎨'],['interface-m25','interface','💬'],['researcher-m25','researcher','🔬'],['project-main','main','🧭']]){
 const inferred=avatar(agent(name,'gone',[],'contributor'));assert(texts(inferred).includes(initial));assert(inferred.title.includes(` · ${role} · `));assert.equal(inferred.children[0].style['--role-ink'],`var(--role-${role})`);
}
assert(texts(avatar(agent('worker-m25','gone',[],'reviewer'))).includes('👓'));
for(const name of ['legacy-agent','woodworker-m25','main-helper']){
 const unknown=avatar(agent(name));assert(texts(unknown).includes('❔'));assert(unknown.title.includes('role not recorded'));assert.equal(unknown.attrs['aria-label'],unknown.title);assert.equal(unknown.style['--role-ink'],undefined);assert.equal(unknown.style['--role-bg'],undefined);
}
const authors={...ready,crew:undefined,entries:[{author:'worker-m25',time:1,text:'Built it',kind:'progress'},{author:'legacy-agent',time:2,text:'Helped',kind:'progress'}]};
for(const mission of [authors,{...authors,crew:[agent('worker-m25','gone',[],'contributor'),agent('legacy-agent')]}]){
 const dossier=dossierContent({...project,agents:[]},mission);assert(texts(dossier).includes('Team'));assert(texts(dossier).includes('👷'));assert(texts(dossier).includes('❔'));assert(all(dossier).some(e=>e.title?.includes('role not recorded')));assert(!texts(dossier).includes('Who did what'));
}
// Mission chips hide main, cap at three, and expose overflow through the dossier.
const many={...active,crew:[agent('project-main','working'),...['worker','reviewer','runner','designer','researcher'].map(role=>({...agent('project-'+role,'working',[],role),short:'short-'+role}))]};
for(const button of modes.slice(0,2)){
 button.events.click();responseData={...fixture,projects:[{...project,missions:[many]}]};await refresh();
 const row=all(target).find(e=>e.tag==='article'),chips=all(row).filter(e=>e.dataset.agent);assert.equal(chips.length,3);assert(!chips.some(e=>e.dataset.agent==='project-main'));assert(texts(row).includes('short-worker'));
 const more=all(row).find(e=>e.className==='who more');assert.equal(more.textContent,'+2');assert(more.title.includes('short-designer'));more.events.click();assert(elements.get('dossier').open);assert(texts(elements.get('dossier-body')).includes('project-main'));elements.get('close-dossier').events.click();
}
// Team filters only the timeline; selection, scroll and keyboard focus survive refresh.
responseData=fixture;await refresh();const missionButton=all(target).find(e=>e.dataset.mission&&e.textContent==='Build the board');missionButton.events.click();
const teamButton=name=>all(elements.get('dossier-body')).find(e=>e.dataset.person===name);
const history=()=>all(elements.get('dossier-body')).find(e=>e.className==='history people');
assert(!texts(elements.get('dossier-body')).includes('Who did what'));
assert.equal(all(history()).filter(e=>e.className==='who small').length,2);
assert(all(history()).filter(e=>e.className==='who small').every(e=>e.tag==='span'&&!e.events.click));
elements.get('dossier').scrollTop=210;teamButton('worker').focus();teamButton('worker').events.click();
assert.equal(teamButton('worker').attrs['aria-pressed'],'true');assert(texts(teamButton('worker')).includes('✕'));assert(texts(elements.get('dossier-body')).includes('Only worker · 1 of 2 · Clear ✕'));
assert(!texts(history()).includes('Reviewed'));assert(texts(history()).includes(MALICIOUS));assert.equal(document.activeElement.dataset.person,'worker');assert.equal(elements.get('dossier').scrollTop,210);
responseData={...fixture,projects:[{...fixture.projects[0],missions:[{...active,entries:[...active.entries,{author:'worker',time:3,kind:'progress',text:'Latest worker update'}]},ready,old,today]}]};await refresh();
assert(texts(elements.get('dossier-body')).includes('Only worker · 2 of 3 · Clear ✕'));assert.equal(document.activeElement.dataset.person,'worker');assert.equal(elements.get('dossier').scrollTop,210);
let clear=all(elements.get('dossier-body')).find(e=>e.dataset.clearPerson);clear.focus();await refresh();assert.equal(document.activeElement.dataset.clearPerson,'worker');document.activeElement.events.click();assert.equal(teamButton('worker').attrs['aria-pressed'],'false');assert.equal(document.activeElement.dataset.person,'worker');assert(texts(history()).includes('Reviewed'));
teamButton('reviewer').events.click();assert(!texts(history()).includes(MALICIOUS));teamButton('reviewer').events.click();assert(texts(history()).includes(MALICIOUS));
teamButton('worker').events.click();elements.get('close-dossier').events.click();missionButton.events.click();assert.equal(teamButton('worker').attrs['aria-pressed'],'false');elements.get('close-dossier').events.click();
const complete=dossierContent(project,{...active,status:'done',done:'Unique outcome',entries:[]});assert.equal(texts(complete).filter(t=>t==='Unique outcome').length,1);assert(texts(complete).includes('Outcome'));assert(texts(complete).includes('No history yet.'));
responseData=fixture;await refresh();
// Last-hour axis clips old work, keeps finished endpoints, and only extends working bars.
const now=Date.now()/1000;
const recent={...active,needs_you:false,entries:[{author:'finished',kind:'decision',time:now-8000,text:'Old decision'}],crew:[
 {name:'finished',short:'finished',role:'worker',status:'done',first:now-7200,last:now-1800},
 {name:'live',short:'live',role:'worker',status:'working',first:now-900,last:now-100},
 {name:'old',short:'old',role:'worker',status:'done',first:now-10000,last:now-8000}]};
doneToggle.checked=true;const chart=timeline([recent],project);doneToggle.checked=false;
const bars=all(chart).filter(e=>e.className?.startsWith('bar '));assert.equal(bars.length,2);
const finished=bars.find(e=>e.className==='bar done');assert.equal(finished.style.left,'0%');assert.equal(finished.style.width,'50%');
const live=bars.find(e=>e.className==='bar working');assert.equal(live.style.left,'75%');assert.equal(live.style.width,'25%');
assert(!all(chart).some(e=>e.className?.split(' ').includes('mark')));assert(texts(chart).includes('Agents · last hour'));
// Reports mark their author's bar, preserve literal hover text, and exclude other kinds/times.
const reportEntries=[
 {author:'live',kind:'report',time:now-600,text:MALICIOUS},
 {author:'finished',kind:'report',time:now-2000,text:'Finished report'},
 {author:'live',kind:'decision',time:now-300,text:'Approved'},
 ...['status','spawn','request','note','progress','done'].map(kind=>({author:'live',kind,time:now-400,text:kind})),
 {author:'live',kind:'report',time:now-4000,text:'Too old'},
 {author:'live',kind:'report',time:now+1,text:'Future'},
 {author:'unknown',kind:'report',time:now-500,text:'Other author'}];
doneToggle.checked=true;const marked=timeline([{...recent,entries:reportEntries}],project);doneToggle.checked=false;
const reports=all(marked).filter(e=>e.className==='mark report');assert.deepEqual(reports.map(e=>e.title),['Finished report',MALICIOUS]);
assert.equal(reports[1].style.left,`${(3000/3600)*100}%`);
assert.equal(all(marked).filter(e=>e.className==='mark decision').length,1);
assert(texts(marked).some(t=>t.includes('Dots: reports')&&t.includes('Diamonds: decisions')));
const multi=timeline([{...recent,entries:reportEntries},{...recent,id:'M94',entries:[{author:'live',kind:'report',time:now-200,text:'Second mission'}]}],project);
const stacked=all(multi).find(e=>e.title==='Second mission');assert(stacked);assert.equal(stacked.style.top,'47px');
const kinds=['report','request','note','status','spawn','progress','decision','done'];
const kindHistory=missionHistory(kinds.map(kind=>({author:'live',time:now,kind,text:`Entry ${kind}`})),new Map());
for(const [i,kind] of kinds.entries()){const row=kindHistory.children[i];assert.equal(row.className,kind==='progress'?'status':kind);assert(texts(row).includes(`Entry ${kind}`));assert(texts(row).includes(kind==='done'?'✓ done':kind));}
for(const button of scopes.slice(1)){button.events.click();await new Promise(resolve=>setImmediate(resolve));assert.equal(button.attrs['aria-pressed'],'true');}
// Missing future fields produce usable dossiers and derive log authors.
const fallback=dossierContent(project,base);assert(texts(fallback).includes(base.title));assert(texts(fallback).includes('No docs recorded.'));assert(texts(fallback).includes('No commits recorded.'));assert(texts(fallback).includes(MALICIOUS));
render(DONE_FOREIGN);assert(!texts(target).some(t=>t.startsWith('former-owner ·')));
render(DONE_LOCAL);assert(texts(target).some(t=>t.startsWith('former-owner ·')));
assert(!all(target).filter(e=>e.tag==='article').some(e=>texts(e).some(t=>t.startsWith('former-owner ·'))));
render({view:'running',projects:[]});assert(texts(target).includes('Nothing running right now'));
// Scope picker, canonical history and full back/forward restoration.
const tick=()=>new Promise(resolve=>setImmediate(resolve));
const indexed={...fixture,start_project:project.project,project_index:[{project:project.project,active:2,needs_you:1},{project:'zzz',active:9,needs_you:0},{project:'aaa',active:3,needs_you:1}],projects_without_missions:2};
responseData=indexed;await refresh();
const beforePicker=location.href;scopes[0].events.click();assert.equal(location.href,beforePicker);assert.equal(scopes[0].attrs['aria-expanded'],'true');
const picker=elements.get('picker'),rows=()=>all(picker).filter(e=>e.attrs.role==='option');
assert.deepEqual(rows().map(e=>e.dataset.project),['aaa',project.project,'zzz']);assert(!all(picker).some(e=>e.type==='search'));assert(texts(picker).includes('2 empty projects not listed'));assert(texts(picker).includes('Board started here'));
// An open picker refreshes counts, order and footer while retaining its focused project.
const focusedProject=document.activeElement.dataset.project;
const pickerBody=all(picker).find(e=>e.className==='pbody');if(pickerBody)pickerBody.scrollTop=48;
responseData={...indexed,project_index:indexed.project_index.map(p=>({...p,needs_you:0})),projects_without_missions:1};await poll();
assert.equal(scopes[0].attrs['aria-expanded'],'true');assert.equal(document.activeElement.dataset.project,focusedProject);
assert.deepEqual(rows().map(e=>e.dataset.project),['zzz','aaa',project.project]);
assert(!texts(picker).includes('1 needs you'));assert(texts(picker).includes('1 empty project not listed'));
assert(!texts(picker).includes('2 empty projects not listed'));
assert.equal(all(picker).find(e=>e.className==='pbody').scrollTop,48);
responseData={...indexed,project_index:[...indexed.project_index,...Array.from({length:6},(_,i)=>({project:'Extra '+i,active:0,needs_you:0}))]};await poll();
assert(all(picker).some(e=>e.type==='search'));assert.equal(document.activeElement.dataset.project,focusedProject);
responseData=indexed;await poll();
let escaped=false;document.events.keydown({key:'Escape',preventDefault(){escaped=true;}});assert(escaped);assert.equal(scopes[0].attrs['aria-expanded'],'false');assert.equal(document.activeElement,scopes[0]);assert.equal(location.href,beforePicker);
scopes[0].events.click();rows().find(e=>e.dataset.project===project.project).events.click();await tick();
assert.equal(new URL(location.href).searchParams.get('scope'),'project');assert.equal(new URL(location.href).searchParams.get('project'),project.project);
const navCount=navigation.length;modes[0].events.click();assert.equal(navigation.length,navCount+(new URL(beforePicker).searchParams.get('mode')==='list'?0:1));
const rowButton=all(target).find(e=>e.dataset.mission&&e.textContent===active.title);rowButton.events.click();const dossierURL=location.href;assert.equal(new URL(dossierURL).searchParams.get('mission'),project.project+'/'+active.id);
const openCount=navigation.length;elements.get('dossier').events.cancel({preventDefault(){}});assert.equal(navigation.length,openCount+1);assert(!new URL(location.href).searchParams.has('mission'));await tick();assert.equal(navigation.length,openCount+1);
const savedMode=memory.get('board-view');location.href='http://localhost/?scope=projects&mode=timeline&mission='+encodeURIComponent(project.project+'/'+active.id);window.events.popstate();await tick();assert.equal(scopes[2].attrs['aria-pressed'],'true');assert.equal(modes[2].attrs['aria-pressed'],'true');assert(elements.get('dossier').open);assert.equal(memory.get('board-view'),savedMode);assert.equal(navigation.length,openCount+1);
location.href='http://localhost/?scope=running&mode=lanes';window.events.popstate();await tick();assert(!elements.get('dossier').open);assert.equal(scopes[1].attrs['aria-pressed'],'true');assert.equal(modes[1].attrs['aria-pressed'],'true');assert.equal(navigation.length,openCount+1);
location.href='http://localhost/?project='+encodeURIComponent(project.project)+'&mission='+active.id+'&view=lanes';window.events.popstate();await tick();assert(elements.get('dossier').open);assert.equal(modes[1].attrs['aria-pressed'],'true');assert.equal(scopes[0].attrs['aria-pressed'],'true');
elements.get('dossier').events.click({target:elements.get('dossier'),clientX:500,clientY:100});assert(!elements.get('dossier').open);assert.equal(new URL(location.href).searchParams.get('mode'),'lanes');assert(!new URL(location.href).searchParams.has('view'));await tick();
responseData={...indexed,project_index:Array.from({length:9},(_,i)=>({project:'Project '+i,active:i,needs_you:0}))};await refresh();scopes[0].events.click();const filter=all(picker).find(e=>e.type==='search');assert(filter);assert.equal(document.activeElement,filter);filter.value='PROJECT 2';filter.events.input();assert.deepEqual(rows().map(e=>e.dataset.project),['Project 2']);// Keep the actual search input and typed filter as a projection removes projects.
const inputBeforePoll=filter;filter.selectionStart=2;filter.selectionEnd=6;
responseData={...indexed,project_index:[{project:'Project 2',active:1,needs_you:1}],projects_without_missions:0};await poll();
assert.equal(all(picker).find(e=>e.type==='search'),inputBeforePoll);assert.equal(document.activeElement,filter);
assert.equal(filter.value,'PROJECT 2');assert.equal(filter.selectionStart,2);assert.equal(filter.selectionEnd,6);
assert.deepEqual(rows().map(e=>e.dataset.project),['Project 2']);assert(texts(picker).includes('1 active'));assert(texts(picker).includes('1 needs you'));
assert(!texts(picker).some(t=>t.includes('empty projects not listed')));
responseData={...responseData,project_index:[{project:'Project 3',active:2,needs_you:0}]};await poll();
assert.equal(document.activeElement,filter);assert(texts(picker).includes('No project matches “PROJECT 2”'));
filter.value='Project 3';filter.events.input();assert.deepEqual(rows().map(e=>e.dataset.project),['Project 3']);
rows()[0].focus();responseData={...responseData,project_index:[]};await poll();assert.equal(document.activeElement,filter);
responseData={...indexed,project_index:Array.from({length:9},(_,i)=>({project:'Project '+i,active:i,needs_you:0}))};await poll();
filter.value='absent';filter.events.input();assert(texts(picker).includes('No project matches “absent”'));
filter.value='';filter.events.input();document.events.keydown({key:'ArrowDown',preventDefault(){}});assert.equal(document.activeElement,rows()[0]);document.events.keydown({key:'ArrowDown',preventDefault(){}});assert.equal(document.activeElement,rows()[1]);document.events.keydown({key:'ArrowUp',preventDefault(){}});assert.equal(document.activeElement,rows()[0]);document.events.click({target:new Element('outside')});assert.equal(scopes[0].attrs['aria-expanded'],'false');
responseData={...indexed,projects:[],known:false};await refresh();assert(texts(target).includes(`No project named ${project.project}`));assert(texts(target).includes('It may have been renamed, or this link came from another machine.'));responseData={...responseData,known:true};await refresh();assert(texts(target).includes(`No missions in ${project.project} yet`));assert(texts(target).includes('Select project'));
// A response for the previous scope cannot overwrite the newly selected scope.
let release;const oldFetch=fetch;fetch=()=>new Promise(resolve=>{release=resolve;});const pending=refresh();advanceSlowRefresh();scopes[1].events.click();
assert.equal(loading.hidden,false);assert.equal(loading.textContent,'Loading missions...');assert.equal(loading.className,'loading');
assert.equal(refreshStatus.textContent,'');assert.equal(refreshStatus.className,'');assert.equal(target.children.length,0);
fetch=oldFetch;responseData={...indexed,view:'running',projects:[]};release({ok:true,json:async()=>indexed});await pending;await tick();assert(texts(target).includes('Nothing running right now'));assert.equal(loading.hidden,true);
// Empty-state picker stays open when its click bubbles to the document.
responseData={...indexed,view:'project',projects:[],known:true};location.href='http://localhost/?scope=project&project='+encodeURIComponent(project.project)+'&mode=list';window.events.popstate();await tick();
let stopped=false;all(target).find(e=>e.textContent==='Select project').events.click({stopPropagation(){stopped=true;}});assert(stopped);assert.equal(scopes[0].attrs['aria-expanded'],'true');
// Initial legacy doc links canonicalize and retain the open dossier without a push.
initialized=false;responseData=indexed;location.href='http://localhost/?project='+encodeURIComponent(project.project)+'&mission='+active.id+'&view=lanes';readURL();const legacyNav=navigation.length;await refresh();await tick();assert.equal(navigation.length,legacyNav+1);assert.equal(navigation.at(-1),'replace');assert.equal(location.href,'http://localhost/?scope=project&project='+encodeURIComponent(project.project)+'&mode=lanes&mission='+encodeURIComponent(project.project+'/'+active.id));assert(elements.get('dossier').open);
// Missing missions do not leave a closed dossier in the canonical initial URL.
initialized=false;location.href='http://localhost/?project='+encodeURIComponent(project.project)+'&mission=M404&mode=list';readURL();await refresh();await tick();assert(!elements.get('dossier').open);assert(!new URL(location.href).searchParams.has('mission'));rowButton.events.click();
// A scope switch preserves its open dossier, and history can restore a dossier outside that scope.
scopes[1].events.click();await tick();assert(elements.get('dossier').open);assert(new URL(location.href).searchParams.has('mission'));
const normalFetch=fetch;fetch=async url=>({ok:true,json:async()=>url.includes('view=project')?indexed:{...indexed,view:'running',projects:[]}});location.href='http://localhost/?scope=running&mode=list&mission='+encodeURIComponent(project.project+'/'+active.id);window.events.popstate();await tick();assert(elements.get('dossier').open);assert(texts(target).includes('Nothing running right now'));fetch=normalFetch;
elements.get('close-dossier').events.click();await tick();
// An open dossier and identity popover lose live overlays on the next projection.
const projectedMission={...active,needs_you:false,latest:'Saved mission report',crew:[{...active.crew[0],status:'gone',activity:'Saved mission report'}],entries:[{author:'worker',kind:'report',time:1,text:'Saved mission report'}]};
const projected={...indexed,projects:[{...project,agents:[],missions:[projectedMission]}]};
responseData=indexed;changeScope('project',project.project);await tick();
all(target).find(e=>e.dataset.mission&&e.textContent===active.title).events.click();
all(target).find(e=>e.dataset.agent==='worker').events.click();assert(!elements.get('agent-info').hidden);
responseData=projected;await poll();
assert(elements.get('agent-info').hidden);assert(!elements.get('agent-identity').textContent.includes('working'));
assert(texts(elements.get('dossier-body')).includes('Saved mission report'));
assert(!all(elements.get('dossier-body')).some(e=>e.title?.includes(' · working')));
assert(all(elements.get('dossier-body')).some(e=>e.href?.includes('path=docs%2Fdecision.md')));
assert(texts(target).includes(`Owner not shown: ${projectedMission.owner}`));
assert(!texts(target).some(t=>t.startsWith('Owner offline:')));
const historicalAvatar=all(target).find(e=>e.dataset.agent==='worker');historicalAvatar.events.click();
assert.equal(elements.get('agent-identity').textContent,'worker · worker · codex · historical');
assert.equal(historicalAvatar.attrs['aria-label'],'worker · worker · codex · historical');
assert(all(elements.get('dossier-body')).some(e=>e.title==='worker · worker · codex · historical'));
elements.get('close-agent-info').events.click();
const historicalTimeline=timeline([{...projectedMission,crew:[{...projectedMission.crew[0],first:Date.now()/1000-60,last:Date.now()/1000,activity:''}]}],projected.projects[0]);
assert(texts(historicalTimeline).includes(projectedMission.id+' · historical'));
assert(all(historicalTimeline).some(e=>e.title===projectedMission.id+' · '+projectedMission.title+' · historical'));
assert.equal(projectedMission.crew[0].status,'gone'); // Presentation leaves the schema untouched.

// Running can lose the mission while its historical dossier remains open and fresh.
responseData=indexed;await poll();
const hiddenRunning={...indexed,view:'running',projects:[]};
fetch=async url=>({ok:true,json:async()=>url.includes('view=project')?projected:hiddenRunning});
changeScope('running');await tick();
assert(texts(target).includes('Nothing running right now'));assert(elements.get('dossier').open);
assert(texts(elements.get('dossier-body')).includes('Saved mission report'));
assert(!all(elements.get('dossier-body')).some(e=>e.title?.includes(' · working')));
modes[2].events.click();assert(texts(elements.get('dossier-body')).includes('Saved mission report'));
// Keep the visible dossier while revalidating, including when validation fails.
let finishDossier;
fetch=async url=>url.includes('view=project')?new Promise(resolve=>{finishDossier=resolve;}):{ok:true,json:async()=>hiddenRunning};
const pendingDossier=poll();await tick();assert(finishDossier);
assert(texts(elements.get('dossier-body')).includes('Saved mission report'));
finishDossier({ok:false});await pendingDossier;
assert(texts(elements.get('dossier-body')).includes('Saved mission report'));
fetch=async url=>({ok:true,json:async()=>url.includes('view=project')?projected:hiddenRunning});await poll();
assert(texts(elements.get('dossier-body')).includes('Saved mission report'));
// Refresh keeps dossiers readable in every scope, including a foreign shared link.
for(const scope of ['project','running','all']){
 for(const outside of [false,true]){
  const scoped=outside?{...indexed,projects:[]}:projected;
  fetch=async url=>({ok:true,json:async()=>outside&&new URL(url,'http://localhost').searchParams.get('project')!==project.project?scoped:projected});
  location.href='http://localhost/?scope='+scope+'&project='+encodeURIComponent(outside?'another-project':project.project)+'&mission='+encodeURIComponent(project.project+'/'+active.id);
  window.events.popstate();await tick();
  const body=elements.get('dossier-body'),sheet=elements.get('dossier');
  const person=all(body).find(e=>e.dataset.person==='worker');person.focus();sheet.scrollTop=210;
  const retained=body.children.slice();let complete;
  const fresh={...projected,projects:[{...projected.projects[0],missions:[{...projectedMission,goal:'Fresh validated goal'}]}]};
  fetch=async url=>outside&&new URL(url,'http://localhost').searchParams.get('view')==='project'&&new URL(url,'http://localhost').searchParams.get('project')===project.project
   ?new Promise(resolve=>{complete=resolve;})
   :{ok:true,json:async()=>outside?structuredClone(scoped):fresh};
  const refreshingDossier=poll();await tick();
  if(outside){
   assert(complete,'out-of-scope dossier must be revalidated');
   assert.deepEqual(body.children,retained,'pending validation must retain the visible DOM');
   modes[1].events.click();assert.deepEqual(body.children,retained,'redraw must not repaint unvalidated data');
   assert.equal(document.activeElement,person);
   complete({ok:true,json:async()=>fresh});
  }
  await refreshingDossier;
  assert(texts(body).includes('Fresh validated goal'));
  assert(!texts(body).includes('Updating mission dossier...'));
  assert.equal(sheet.scrollTop,210);assert.equal(document.activeElement.dataset.person,'worker');
  // Successful validation of deletion closes the sheet rather than trusting old data.
  fetch=async()=>({ok:true,json:async()=>({...indexed,projects:[]})});await poll();
  assert(!sheet.open);await tick();
 }
}
fetch=async url=>({ok:true,json:async()=>url.includes('view=project')?projected:hiddenRunning});
location.href='http://localhost/?scope=running&mission='+encodeURIComponent(project.project+'/'+active.id);window.events.popstate();await tick();
// A delayed project response cannot restore a dossier closed and reopened in between.
fetch=async url=>url.includes('view=project')?new Promise(resolve=>{finishDossier=resolve;}):{ok:true,json:async()=>hiddenRunning};
const obsoleteDossier=poll();await tick();elements.get('close-dossier').events.click();
openDossier(projected.projects[0],projectedMission,null);
finishDossier({ok:true,json:async()=>indexed});await obsoleteDossier;
assert(texts(elements.get('dossier-body')).includes('Saved mission report'));
assert(!all(elements.get('dossier-body')).some(e=>e.title?.includes(' · working')));
elements.get('close-dossier').events.click();await tick();
// Switching away and back invalidates a response even when the scope names match.
fetch=normalFetch;responseData=projected;changeScope('project',project.project);await tick();
let finishScope;fetch=()=>new Promise(resolve=>{finishScope=resolve;});const obsoleteScope=poll();
changeScope('running');changeScope('project',project.project);
fetch=normalFetch;responseData=projected;finishScope({ok:true,json:async()=>indexed});await obsoleteScope;
assert(!texts(target).includes(active.ask));await tick();
assert(texts(target).includes('Saved mission report'));
fetch=normalFetch;
// Polling preserves rendered missions, shows only a delayed hint, and recovers.
const retained=target.children.slice();const savedFetch=fetch;
let finishSlow;fetch=()=>new Promise(resolve=>{finishSlow=resolve;});
const slowPoll=poll();assert.equal(loading.hidden,true);assert(!refreshStatus.className);
assert.deepEqual(target.children,retained);advanceSlowRefresh();
assert.equal(refreshStatus.textContent,'Updating missions...');assert.equal(refreshStatus.className,'loading');
assert.deepEqual(target.children,retained);finishSlow({ok:false});await slowPoll;
assert(refreshStatus.textContent.includes('Refresh failed; retrying'));assert.equal(refreshStatus.className,'');
assert.deepEqual(target.children,retained);assert.equal(timers.size,0);
fetch=async()=>({ok:true,json:async()=>{throw Error('Invalid JSON');}});await poll();
assert(refreshStatus.textContent.includes('retrying'));assert.deepEqual(target.children,retained);
fetch=savedFetch;await poll();assert(refreshStatus.textContent.startsWith('Updated '));
assert.equal(loading.hidden,true);assert.equal(timers.size,0);
// First load outside a project defaults to all, including canonical replacement.
initialized=false;responseData={view:'current',projects:[],start_project:'',project_index:[]};location.href='http://localhost/';readURL();await refresh();await tick();assert.equal(location.href,'http://localhost/?scope=all&mode='+memory.get('board-view'));

})().catch(error=>{console.error(error);process.exitCode=1;});
'''
 node=shutil.which('node')
 if node is None:
  print('SKIP: board web DOM rendering check needs Node.js; HTTP and JSON checks still run')
 else:
  subprocess.run([node,'-e',dom+script+'\nconst DATA='+json.dumps(current)+';const MALICIOUS='+json.dumps(malicious)+';const DONE_FOREIGN='+json.dumps(done_foreign)+';const DONE_LOCAL='+json.dumps(done_local)+';const NESTED_VIEWS='+json.dumps(nested_views)+';'+checks],check=True)
 # Empty attention uses the neutral lane palette; unknown avatars inherit neutral tokens.
 css=page.decode()
 assert '.lane-needs:not(.lane-empty){background:var(--needs-solid);color:var(--needs-on)}' in css
 assert '.lane-needs.lane-empty>h3{color:var(--muted)}' in css
 assert '.lane{min-width:0;background:var(--lane-done)' in css
 assert '.avatar{--role-ink:var(--muted);--role-bg:var(--track)' in css
 # Text contrast applies to both themes across panels, lanes and callouts.
 def luminance(color):
  values=[int(color[i:i+2],16)/255 for i in (1,3,5)]
  return sum(w*(v/12.92 if v<=.04045 else ((v+.055)/1.055)**2.4) for w,v in zip((.2126,.7152,.0722),values))
 for theme_rule in re.findall(r':root(?:\[data-theme=dark\])?\{([^}]+)',page.decode())[:2]:
  tokens=dict(re.findall(r'--([\w-]+):(#[0-9a-f]+)',theme_rule))
  tokens={k:('#'+''.join(c*2 for c in v[1:]) if len(v)==4 else v) for k,v in tokens.items()}
  for fg,bg in [('ink','bg'),('ink','panel'),('muted','bg'),('muted','panel'),('muted','track'),('ink','track'),('accent','panel'),('needs','needs-bg'),('run','run-bg'),('design','design-bg'),('accent','bg'),('needs-on','needs-solid'),('run','lane-run'),('design','lane-ready'),('muted','lane-done')]+[(f'role-{role}',f'role-{role}-bg') for role in ['main','designer','interface','worker','reviewer','runner','researcher']]:
   a,b=sorted([luminance(tokens[fg]),luminance(tokens[bg])]);ratio=(b+.05)/(a+.05)
   assert ratio>=7,(fg,bg,ratio,tokens)
 # Registered Markdown and report reading use the same HTTP handler with a stub snapshot.
 # The Rust leg runs the binary's board-serve unit, which takes its snapshot
 # from the TMUX_AGENTS_STUB_DIR stub tmux-agents-board; the bash leg loads the module.
 import threading
 from urllib.parse import urlencode
 rust_doc=os.environ.get('TMUX_AGENTS_IMPL')=='rust'
 DOC_LIMIT=512*1024
 repo=tmp/'doc-repo';repo.mkdir();(repo/'docs').mkdir()
 outside=tmp/'outside.md';outside.write_text('outside secret')
 os.environ['HOME']=str(tmp)
 markdown_text='''# Plan

A **bold** and *emphasized* paragraph with `inline <code>`.

<script>alert("x")</script>

- First
  - Nested
    1. Deep
- Second

> Quoted **text**

```python
<script>not executable</script>
```

| Name | Value |
| --- | --- |
| Safe | **Yes** |

[related](next.md#next) [web](https://example.com) [bad](javascript:alert) [unregistered](missing.md) [anchor](#plan)
'''
 (repo/'docs/plan.md').write_text(markdown_text)
 (repo/'docs/next.md').write_text('# Next')
 (repo/'docs/private.md').write_text('not registered')
 (repo/'docs/not-markdown.txt').write_text('not Markdown')
 (repo/'docs/large.md').write_bytes(b'x'*(DOC_LIMIT+1))
 (repo/'docs/link.md').symlink_to(outside)
 worktree=tmp/'doc-worktree';worktree.mkdir();(worktree/'work.md').write_text('# Worktree')
 files=['docs/missing.md','docs/plan.md','docs/next.md','docs/not-markdown.txt','docs/large.md','docs/link.md','../outside.md','~/outside.md','~/doc-repo/docs/plan.md']
 docs=[dict(path=path,root='repo',source='set') for path in files]+[dict(path='work.md',root='worktree',source='set')]
 report='m123456789abc';expiry=int(time.time())+600
 reports=tmp/'state/tmux-agents/doc-test/messages';reports.mkdir(parents=True)
 (reports/(report+'.txt')).write_text('# Retained report\n\nSafe text')
 docs.append(dict(report=report,summary='Review report',time=int(time.time()),expires=expiry,source='report'))
 expired='m123456789abd';(reports/(expired+'.txt')).write_text('expired secret')
 docs.append(dict(report=expired,expires=1,source='report'))
 linked='m123456789abe';(reports/(linked+'.txt')).symlink_to(outside)
 docs.append(dict(report=linked,expires=expiry,source='report'))
 doc_mission=dict(id='M85-1',worktree=str(worktree),docs=docs)
 doc_data=dict(projects=[dict(project='doc-fixture',repo=str(repo),missions=[doc_mission])])
 stub=tmp/'doc-bin/tmux-agents-board';stub.parent.mkdir()
 stub.write_text('#!/usr/bin/env python3\nprint('+repr(json.dumps(doc_data))+')\n');stub.chmod(0o755)
 if rust_doc:
  doc_server=subprocess.Popen([os.environ['TMUX_AGENTS_RS'],'board-serve','0'],stdout=subprocess.PIPE,text=True,
                              env=dict(os.environ,TMUX_AGENTS_STUB_DIR=str(stub.parent)))
  assert select.select([doc_server.stdout],[],[],10)[0],'Rust doc server did not announce readiness'
  doc_base=doc_server.stdout.readline().strip().split(' ',2)[2]
  assert doc_base.startswith('http://127.0.0.1:'),doc_base
 else:
  import importlib.util
  sys.path.insert(0,str(Path(helper).parent))
  spec=importlib.util.spec_from_file_location('board_serve',helper)
  module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
  doc_server=module.BoardHTTPServer(('127.0.0.1',0),module.make_handler(stub))
  thread=threading.Thread(target=doc_server.serve_forever,daemon=True);thread.start()
  doc_base=f'http://127.0.0.1:{doc_server.server_port}'
 def document_response(**values):
  url=doc_base+'/doc?'+urlencode(dict(project='doc-fixture',mission='M85-1',**values))
  try:
   with urlopen(url,timeout=5) as response:return response.status,response.read().decode()
  except HTTPError as error:return error.code,error.read().decode()
 try:
  # Use a strict snapshot boundary to prove project names never become argv.
  # A failed assertion fails the snapshot, so the request would get a 503.
  stub.write_text('#!/usr/bin/env python3\nimport sys\nassert sys.argv[1:] in (["--json"], ["--json", "--projects"], ["--json", "--running"])\nprint('+repr(json.dumps(doc_data))+')\n')
  # The in-process module also proves the name is never opened as a path.
  opened_paths=[]
  def audit(event,args):
   if event=='open': opened_paths.append(str(args[0]))
  if not rust_doc: sys.addaudithook(audit)
  for name in ('../doc-repo/docs/plan.md',str(outside)):
   opened_paths.clear()
   with urlopen(doc_base+'/board.json?'+urlencode(dict(view='project',project=name))) as response:
    data=json.load(response)
   assert data['projects']==[] and data['known'] is False,data
   assert not any(name in path for path in opened_paths),(name,opened_paths)
  # Counts agree with the page: explicit attention, decisions and nested crew.
  saved_data=json.loads(json.dumps(doc_data))
  doc_data['projects']=[dict(project='counts',missions=[dict(id='M1',status='done',needs_you=True),dict(id='M2',status='needs-decision'),dict(id='M3',status='active',crew=[dict(name='main',status='needs you')]),dict(id='M4',status='active')],agents=[dict(name='main',status='needs you',children=[dict(board_mission='M4',status='needs you')])]),dict(project='solo',missions=[],agents=[dict(name='main',status='permission',children=[dict(name='helper',status='needs you')])]),dict(project='empty',missions=[])]
  stub.write_text('#!/usr/bin/env python3\nimport sys\nprint('+repr(json.dumps(doc_data))+' if "--projects" in sys.argv else '+repr(json.dumps(dict(projects=[])))+')\n')
  for view in ('current','running','projects','project'):
   with urlopen(doc_base+'/board.json?'+urlencode(dict(view=view,project='counts'))) as response: data=json.load(response)
   assert data['start_project']=='' and data['project_index']==[dict(project='counts',active=3,needs_you=4),dict(project='solo',active=0,needs_you=2)],data
   assert data['projects_without_missions']==1,data
  # A start project without a mission directory is absent from --projects; current keeps its own board.
  solo=dict(projects=[dict(project='solo',missions=[],agents=[])])
  stub.write_text('#!/usr/bin/env python3\nimport sys\nprint('+repr(json.dumps(dict(projects=[])))+' if "--projects" in sys.argv else '+repr(json.dumps(solo))+')\n')
  with urlopen(doc_base+'/board.json?view=current') as response: data=json.load(response)
  assert data['start_project']=='solo' and [p['project'] for p in data['projects']]==['solo'],data
  # Projected snapshots remove live attention, while registered history survives.
  live_mission=dict(saved_data['projects'][0]['missions'][0],status='active',owner='worker',latest='Saved mission report',crew=[dict(name='worker',status='needs you',activity='Unique live pane activity')])
  history_mission=dict(live_mission,crew=[dict(name='worker',status='gone',activity='Saved mission report')])
  for visible in (True,False,True):
   projected=dict(projects=[dict(saved_data['projects'][0],agents=[],missions=[live_mission if visible else history_mission])])
   running=projected if visible else dict(projects=[])
   stub.write_text('#!/usr/bin/env python3\nimport sys\nprint('+repr(json.dumps(running))+' if "--running" in sys.argv else '+repr(json.dumps(projected))+')\n')
   for view in ('current','running','projects','project'):
    with urlopen(doc_base+'/board.json?'+urlencode(dict(view=view,project='doc-fixture'))) as response:
     assert response.headers['Cache-Control']=='no-store'
     data=json.load(response)
    assert data['project_index']==[dict(project='doc-fixture',active=1,needs_you=int(visible))],data
    assert ('Unique live pane activity' in json.dumps(data))==visible,data
    if view!='running' or visible:
     historical=data['projects'][0]['missions'][0]
     assert historical['owner']=='worker' and historical['latest']=='Saved mission report'
     assert historical['docs']==live_mission['docs']
    else: assert data['projects']==[],data
   assert document_response(path='docs/plan.md',root='repo')[0]==200
   assert document_response(report=report)[0]==200
  doc_data=saved_data
  doc_mission=doc_data['projects'][0]['missions'][0]
  stub.write_text('#!/usr/bin/env python3\nprint('+repr(json.dumps(doc_data))+')\n')
  code,rendered=document_response(path='docs/plan.md',root='repo',view='timeline')
  assert code==200,rendered
  for expected in ('<h1 id="plan">Plan</h1>','<strong>bold</strong>','<em>emphasized</em>','<code>inline &lt;code&gt;</code>','<blockquote>','<table>','<ul>','<ol>','&lt;script&gt;','Back to mission dossier','scope=project&amp;project=doc-fixture&amp;mode=timeline&amp;mission=doc-fixture%2FM85-1','path=docs%2Fnext.md','<a href="#plan">'):
   assert expected in rendered,expected
  assert '<script>alert' not in rendered and 'href="javascript:' not in rendered
  assert 'href="missing.md"' not in rendered
  assert document_response(path='~/doc-repo/docs/plan.md',root='repo')[0]==200
  assert document_response(path='work.md',root='worktree')[0]==200
  assert document_response(report=report)[0]==200
  for params in [dict(path=path) for path in ['docs/private.md','../outside.md',str(outside),'docs/link.md','docs/not-markdown.txt','docs/large.md','docs/../docs/plan.md']]+[dict(report=r) for r in [expired,linked,'m000000000000','../outside']]+[dict(path='work.md',root='repo')]:
   assert document_response(**params)[0]==404,params
  for params,reason in [
   (dict(path='docs/private.md'),'This document is not registered for M85-1'),
   (dict(path='docs/missing.md'),'File not found at docs/missing.md (root: repo)'),
   (dict(path='docs/not-markdown.txt'),'Not a Markdown file'),
   (dict(path='docs/link.md'),'This document is outside its registered root'),
   (dict(path='../outside.md'),'This document is outside its registered root'),
   (dict(path='~/outside.md'),'This document is outside its registered root'),
   (dict(path='docs/large.md'),'This document could not be read'),
   (dict(report=expired),'This report is not registered or has expired')]:
   code,reason_page=document_response(**params,view='timeline')
   assert code==404 and reason in reason_page,(params,code,reason_page)
   assert 'Back to mission dossier' in reason_page and 'mode=timeline' in reason_page
   assert 'board-theme' in reason_page and str(tmp) not in reason_page
  def update_doc_snapshot():
   stub.write_text('#!/usr/bin/env python3\nprint('+repr(json.dumps(doc_data))+')\n')
  doc_mission['worktree']=''
  update_doc_snapshot()
  code,reason_page=document_response(path='work.md',root='worktree')
  assert code==404 and 'M85-1 has no worktree recorded' in reason_page
  doc_mission['worktree']='../doc-worktree'
  update_doc_snapshot()
  assert document_response(path='work.md',root='worktree')[0]==200
  (worktree/'work.md').unlink()
  code,reason_page=document_response(path='work.md',root='worktree')
  assert code==404 and 'File not found at work.md (root: worktree)' in reason_page
  assert str(tmp) not in reason_page
  old_report=reports/(report+'.txt')
  os.utime(old_report,(1,1));assert document_response(report=report)[0]==404
  os.utime(old_report,None)
  # Same registered id in two socket stores is ambiguous, just as in tmux-read.
  duplicate=tmp/'state/tmux-agents/doc-duplicate/messages';duplicate.mkdir(parents=True)
  (duplicate/(report+'.txt')).write_text('duplicate')
  assert document_response(report=report)[0]==404
 finally:
  if rust_doc: doc_server.terminate();doc_server.communicate(timeout=5)
  else: doc_server.shutdown();doc_server.server_close();thread.join(timeout=5)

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
 # A failed refresh serves the last good snapshot, marked stale, not a 503.
 failed=json.loads(fetch('/board.json')[0])
 assert failed['stale'] is True and failed['snapshot_time']>0 and failed['projects'],failed
 Path(os.environ['SERVE_FAIL']).unlink()
 assert json.loads(fetch('/board.json')[0])['stale'] is False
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
python.write_text('#!/bin/sh\n'
                  'case "$2" in */tmux_agents_core.py|*/tmux_agents_mission.py|*/tmux_agents_board.py) exec '+shlex.quote(sys.executable)+' "$@" ;; esac\n'
                  'printf "%s\\n" "$$" >"$SERVE_PID"\n'
                  'IFS= read -r go <"$SERVE_GATE"\n'
                  'exec '+shlex.quote(sys.executable)+' "$@"\n')
python.chmod(0o755)
# Rust launches the server directly. Gate that executable at the same boundary.
if os.environ.get('TMUX_AGENTS_IMPL')=='rust':
 rust=tmp/'bin/gated-rust'
 rust.write_text('#!/bin/sh\n'
                 'if [ "$1" = board-serve ]; then\n'
                 '  printf "%s\\n" "$$" >"$SERVE_PID"\n'
                 '  IFS= read -r go <"$SERVE_GATE"\n'
                 'fi\n'
                 'exec '+shlex.quote(os.environ['TMUX_AGENTS_RS'])+' "$@"\n')
 rust.chmod(0o755)
 os.environ['TMUX_AGENTS_RS']=str(rust)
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

def watch(args, stop='q', width=120, conflict=False, terminal_error=False, expected_view='current-running', expected_all=False, startup_signal=None, rust_hup=False):
 master,slave=pty.openpty()
 fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',30,width,0,0))
 def terminal():
  os.setsid()
  # Startup cancellation needs no controlling terminal. Otherwise session
  # leader exit sends HUP to the child and can conceal missing server cleanup.
  if not (startup_signal or rust_hup): fcntl.ioctl(0,termios.TIOCSCTTY,0)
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
 if rust_hup:
  command=[env['TMUX_AGENTS_RS'],'board-ui',*args]
  env['TMUX_AGENTS_RUST_TRACE']=str(tmp/'startup.trace')
 if startup_signal:
  # The injected kill and PID assignment below only run in the Bash launcher.
  env['TMUX_AGENTS_RUST']='none'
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
  if rust_hup:
   # The wrapper is alive and waiting on our FIFO. Only the Rust parent gets HUP.
   server_pid=int(pid_file.read_text())
   assert not gone(server_pid)
   child.send_signal(signal.SIGHUP)
   deadline=time.monotonic()+8
   while b'\x1b[?25h' not in data and time.monotonic()<deadline:
    if select.select([master],[],[],.1)[0]: data+=os.read(master,65536)
   assert b'\x1b[?25h' in data and b'\x1b[?25l' not in data,data
   assert gone(server_pid),f'orphan during Rust startup: {server_pid}'
   os.close(master);master=None
   assert child.wait(timeout=8)==128+signal.SIGHUP,child.returncode
   assert 'board-ui\thandled' in (tmp/'startup.trace').read_text().splitlines()
   return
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
   assert ('Earlier done 6' in plain)==(expected_view in ('current','projects')),plain
   assert ('Other' in plain)==(expected_view=='projects'),plain
   if expected_view=='current-running': assert 'Nothing running in ' in plain,plain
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
if os.environ.get('TMUX_AGENTS_IMPL')=='rust':
 watch(['--watch','1','--serve','0'],rust_hup=True)
for startup_signal in ('HUP','TERM','INT'):
 watch(['--watch','1','--serve','0'],startup_signal=startup_signal)
watch(['--watch','1','--serve','0'])
watch(['--serve','0','--watch','1','--running'],stop=signal.SIGTERM,expected_view='running')
watch(['--watch','1','--projects','--serve','0'],stop=signal.SIGHUP,expected_view='projects')
watch(['--all','--serve','0','--watch','1'],stop=signal.SIGINT,expected_view='current',expected_all=True)
watch(['--watch','1','--serve','0'],width=28)
watch(['--serve','0','--watch','1'],stop='close')
watch(['--watch','--serve','0'],terminal_error=True)
with socket.socket() as occupied:
 occupied.bind(('127.0.0.1',0));occupied.listen()
 watch(['--serve',str(occupied.getsockname()[1]),'--watch'],conflict=True)
print('PASS: board serve routes, views, readiness gate, startup signals, footer and q/INT/TERM/HUP/error server cleanup')
PY
# Snapshot cache: single flight, stale on slow refresh, 503 only without a good snapshot.
# The module test runs on the bash leg only; cargo covers the same cases for
# the Rust cache in cmd/board_serve/http.rs (routes,
# slow_refresh_shares_flight_and_serves_stale, five_waiters_share_one_flight,
# optional_start_snapshot_is_not_waited_on_and_never_stale).
if [ "${TMUX_AGENTS_IMPL:-}" != rust ]; then
python3 - "$here/bin/tmux-agents-board-serve.py" "$tmp" <<'PY'
import sys
sys.dont_write_bytecode=True
import importlib.util,json,threading,time
from pathlib import Path
sys.path.insert(0,str(Path(sys.argv[1]).parent))
spec=importlib.util.spec_from_file_location('serve',sys.argv[1]);serve=importlib.util.module_from_spec(spec);spec.loader.exec_module(serve)
tmp=Path(sys.argv[2]);count=tmp/'runs';gate=tmp/'gate';stub=tmp/'cache-stub'
stub.write_text('#!/usr/bin/env python3\nimport json,os,time\nopen(%r,"a").write("x")\nwhile os.path.exists(%r): time.sleep(0.05)\nif os.path.exists(%r): raise SystemExit(1)\nprint(json.dumps(dict(projects=[],n=len(open(%r).read()))))\n'%(str(count),str(gate),str(tmp/'boom'),str(count)));stub.chmod(0o755)
cache=serve.SnapshotCache(stub,ttl=60,wait=0.3,start_ttl=60,hard_wait=0.5)
gate.touch()
try: cache.get_many([(('--projects',),60)]); raise AssertionError('no good snapshot must be unavailable')
except serve.SnapshotUnavailable: pass
gate.unlink();time.sleep(0.5)
out=[]
def go(): out.append(cache.get_many([(('--projects',),60)]))
threads=[threading.Thread(target=go) for _ in range(5)]
[t.start() for t in threads];[t.join() for t in threads]
assert len(out)==5 and len(count.read_text())<=2 and all(not o[2] for o in out),(count.read_text(),out)
runs=len(count.read_text())
cache.get_many([(('--projects',),60)]);assert len(count.read_text())==runs,'fresh cache reran'
gate.touch()
values,taken,stale=cache.get_many([(('--projects',),0)])
assert stale is True and values[0]['projects']==[],'slow refresh must serve stale'
gate.unlink()
entry=cache.entries[('--projects',)]
while entry['flight'] is not None: time.sleep(0.05)
(tmp/'boom').touch()
assert cache.get_many([(('--projects',),0)])[2] is True,'failed refresh must serve stale'
# An optional (start) snapshot is not waited on once cached and never marks the result stale.
(tmp/'boom').unlink()
cache.get_many([((),0.001,True)])
gate.touch()
time.sleep(0.01)
t0=time.monotonic();values,taken,stale=cache.get_many([((),0.001,True)])
assert time.monotonic()-t0<0.25 and stale is False,(stale,)
gate.unlink()
# The last optional refresh still runs the stub (gate poll, count write) in a
# daemon thread. Wait for every flight so nothing writes into $tmp after exit.
deadline=time.monotonic()+10
while any(e['flight'] is not None for e in cache.entries.values()):
 assert time.monotonic()<deadline,'snapshot refresh outlived the test'
 time.sleep(0.05)
print('PASS: board snapshot cache single flight and stale fallback')
PY
fi
