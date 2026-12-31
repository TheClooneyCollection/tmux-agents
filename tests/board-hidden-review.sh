#!/usr/bin/env bash
# Hidden snapshot review regressions: option framing, documents, tags and links.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-board-hidden-review.XXXXXX")"
sock="tmux-board-hidden-review-$$"
export BOARD_REAL_TMUX
. "$here/tests/helpers/environment.sh"
BOARD_REAL_TMUX="$(command -v tmux)"
export XDG_STATE_HOME="$tmp/state"
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/bin" "$tmp/alpha" "$tmp/beta"
for agent in claude codex; do
  printf '#!/bin/sh\nprintf "stub agent ready\\n"\nexec cat\n' > "$tmp/bin/$agent"
done
chmod +x "$tmp/bin/claude" "$tmp/bin/codex"
"$BOARD_REAL_TMUX" -L "$sock" -f /dev/null new-session -d -s work -x 240 -y 40 -c "$tmp/alpha" "$tmp/bin/codex"
"$BOARD_REAL_TMUX" -L "$sock" has-session
S="$("$BOARD_REAL_TMUX" -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) echo "ABORT: unsafe socket '$S'"; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0 NO_COLOR=1
"$BOARD_REAL_TMUX" -L "$sock" set -g default-shell /bin/sh
python3 - "$here" "$tmp" "$sock" "${1:-all}" <<'PY'
import json, os, subprocess, sys, time
from pathlib import Path
here,tmp=map(Path,sys.argv[1:3]); sock,case=sys.argv[3:]
cli=str(here/'bin/tmux-agents')
def t(*args): return subprocess.check_output([os.environ['BOARD_REAL_TMUX'],'-L',sock,*args],text=True).strip()
def option(p,value=None,scope='p',key='@hidden'):
 args=['set-option','-'+scope+('u' if value is None else ''),'-t',p,key]
 if value is not None: args.append(value)
 t(*args)
def setup(p,name,parent='-',tag=''):
 for k,v in dict(agent=name,parent=parent,tracked='1',state='working',activity='LIVE-'+name,mission=tag,role='worker').items():
  option(p,v,key='@'+k)
def pane(name,directory,parent='-',tag=''):
 p=t('new-window','-d','-t','work','-c',str(directory),'-P','-F','#{pane_id}',str(tmp/'bin/codex'))
 setup(p,name,parent,tag)
 return p
def board(*args,cwd=None): return subprocess.check_output([cli,'board',*(['--current-all'] if '--json' not in args else []),*args],cwd=cwd or tmp/'alpha',text=True)
def snapshots(*args,cwd=None): return json.loads(board('--json',*args,cwd=cwd))['projects']
def flat(nodes): return [a for n in nodes for a in [n,*flat(n['children'])]]
def nodes(*args): return {a['pane']:a for p in snapshots(*args) for a in flat(p['agents'])}
def project(name,*args,cwd=None): return next(p for p in snapshots(*args,cwd=cwd) if p['project']==name)
root=tmp/'state/tmux-agents/missions'
for name in ('alpha','beta'): (root/name).mkdir(parents=True)
def mission(name,mid='M1',owner='owner',extra=''):
 p=root/name/(mid+'.mission')
 p.write_text(f'id={mid}\ntitle=Stored {name} {mid}\nowner={owner}\nstatus=active\ncreated=100\nupdated=200\n'+extra)
 return p
setup('%0','owner')
deadline=time.monotonic()+5
while 'stub agent ready' not in t('capture-pane','-p','-t','%0'):
 assert time.monotonic()<deadline,'stub did not start'
if case in ('all','options'):
 # A valid arbitrary string must not consume the next pane's exact true value.
 second=pane('second',tmp/'alpha'); number=second[1:]
 option('%0','ordinary\nboard-hidden:p0:%0')
 option(second,'true')
 assert second not in nodes(),nodes()
 assert '%0' in nodes() and 'LIVE-second' not in board()
 # The last ID in a batch can contain the same boundary text without failing.
 window=t('display-message','-p','-t',second,'#{window_id}')
 option(window,'ordinary\nboard-hidden:w'+window[1:]+':'+window,'w')
 assert second not in nodes() and '%0' in nodes()
 option('%0'); option(second); option(window,None,'w')
 # Quotes, escape sequences and controls remain exact literals.
 for value in ('"true"',"'1'",'true\n','true\\n','1\t','1\r','false\ntrue'):
  option(second,value)
  assert second in nodes(),repr(value)
 option(second); t('kill-pane','-t',second)
 print('PASS: arbitrary quoted options cannot collide with batch boundaries')
if case in ('all','documents'):
 # A non-current project's stored document keeps its repository root even when
 # its last pane is filtered, including a fresh invocation and named lookup.
 subprocess.check_call(['git','init','-q',str(tmp/'alpha')])
 (tmp/'alpha/review.md').write_text('# Registered historical document\n')
 record=mission('alpha',extra='doc=review.md\ndoc-root=repo:review.md\n')
 before=record.read_bytes()
 # The board keeps its repository and the real server still serves the
 # document from it, before and after its last pane is hidden.
 import select
 from urllib.request import urlopen
 server=subprocess.Popen([os.environ['TMUX_AGENTS_RS'],'__unit','board-serve','0'],cwd=tmp/'beta',
                         stdout=subprocess.PIPE,text=True,env={k:v for k,v in os.environ.items() if k!='TMUX_AGENTS_STUB_DIR'})
 try:
  assert select.select([server.stdout],[],[],10)[0],'board-serve did not announce readiness'
  base=server.stdout.readline().strip().split(' ',2)[2]
  assert base.startswith('http://127.0.0.1:'),base
  def document():
   p=project('alpha','--projects',cwd=tmp/'beta'); m=p['missions'][0]
   assert p['repo']==str((tmp/'alpha').resolve()),p
   assert [(d.get('path'),d.get('root')) for d in m['docs']]==[('review.md','repo')],m
   with urlopen(base+'/doc?project=alpha&mission=M1&path=review.md&root=repo',timeout=10) as r:
    assert r.status==200,r.status
    return r.read().decode()
  assert 'historical document' in document()
  option('%0','true')
  assert 'historical document' in document()
 finally:
  server.terminate(); server.communicate(timeout=5)
 p=project('alpha','--projects',cwd=tmp/'beta'); assert p['agents']==[],p
 assert record.read_bytes()==before
 option('%0'); record.unlink()
 print('PASS: registered historical documents retain a non-current repository')
if case in ('all','tags'):
 setup('%0','owner',tag='M1')
 child=pane('child',tmp/'beta','%0','M1')
 unrelated=pane('unrelated',tmp/'beta',tag='M1')
 record=mission('alpha')
 assert any(m['id']=='M1' for m in project('alpha','--running')['missions'])
 option('%0','true')
 for view in ((),('--projects',),('--running',)):
  p=project('alpha',*view); m=p['missions'][0]; agents=flat(p['agents'])
  a=next(a for a in agents if a['pane']==child)
  assert m['tagged_live'] and not m['owner_live'] and a['board_mission']=='M1' and a['parent']=='-',(p,view)
  assert all(a['pane']!=unrelated for a in agents),p
  assert any(c['name']=='child' and c['activity']=='LIVE-child' for c in m['crew']),m
  assert 'Stored alpha M1' in board(*view) and 'LIVE-child' in board(*view)
 # A same-number mission in another project has independent membership.
 other=mission('beta',owner='elsewhere')
 a=project('alpha','--projects'); b=project('beta','--projects')
 assert all(c['name']!='unrelated' for c in a['missions'][0]['crew']),a
 assert any(c['name']=='unrelated' for c in b['missions'][0]['crew']),b
 # An intervening different tag blocks inheritance through a more distant one.
 mid=pane('middle',tmp/'beta','%0','M2')
 grand=pane('grand',tmp/'beta',mid,'M1'); option(mid,'true')
 a=project('alpha'); node=next(a for a in flat(a['agents']) if a['pane']==grand)
 assert node['board_mission']=='',a
 for p in (child,unrelated,mid,grand): t('kill-pane','-t',p)
 option('%0'); setup('%0','owner'); record.unlink(); other.unlink()
 print('PASS: surviving tagged cross-directory children retain mission membership')
if case in ('all','usage'):
 # The same live interface can have distinct projected lifetime usage in two
 # projects. Current, All and Running must agree with each mission's crew.
 setup('%0','owner',tag='M1'); option('%0','true')
 child=pane('usage-interface',tmp/'beta','%0','M1')
 option(child,'interface',key='@role')
 records=[mission('alpha'),mission('beta',owner='elsewhere')]
 logs=[]
 for name,count in (('alpha',1),('beta',5)):
  log=root/name/'M1.log'; logs.append(log)
  log.write_text(''.join(f'{100+n}\twriter\tspawn\tspawned helper{n} (worker)\n' for n in range(count)))
 for cwd in (tmp/'alpha',tmp/'beta'):
  for view in ((),('--projects',),('--running',)):
   for p in snapshots(*view,cwd=cwd):
    expected={'alpha':1,'beta':5}[p['project']]
    m=p['missions'][0]; a=next(a for a in flat(p['agents']) if a['pane']==child)
    c=next(c for c in m['crew'] if c['name']=='usage-interface')
    assert (m['helpers'],c['helpers'],a['helpers'])==(expected,expected,expected),(cwd,view,p)
    assert a['helper_limit']==m['helper_limit']==5,(cwd,view,p)
    section=board(*view,cwd=cwd).split('Mission board · '+p['project'],1)[1].split('Mission board · ',1)[0]
    assert f'usage-interface ({expected}/5 agents)' in section,section
 for f in records+logs: f.unlink()
 t('kill-pane','-t',child); option('%0'); setup('%0','owner')
 print('PASS: live helper usage remains local to each project projection')
if case in ('all','legacy'):
 # A saved owner can establish a mission root without any live tag. Hiding an
 # untagged middle pane must preserve the tagged grandchild's prior mission.
 setup('%0','owner'); option('%0','idle',key='@state')
 middle=pane('legacy-middle',tmp/'alpha','%0'); option(middle,'idle',key='@state')
 grand=pane('legacy-grand',tmp/'beta',middle,'M1')
 record=mission('alpha')
 for view in ((),('--projects',),('--running',)):
  p=project('alpha',*view)
  assert next(a for a in flat(p['agents']) if a['pane']==grand)['board_mission']=='M1',p
 option(middle,'true')
 for view in ((),('--projects',),('--running',)):
  p=project('alpha',*view); m=p['missions'][0]; agents=flat(p['agents'])
  a=next(a for a in agents if a['pane']==grand)
  assert a['board_mission']=='M1' and a['parent']=='-',p
  assert all(a['pane']!=middle and a['parent']!=middle for a in agents),p
  assert m['tagged_live'] and m['owner_live'],m
  assert any(c['name']=='legacy-grand' for c in m['crew']),m
  if not view or view==('--projects',):
   assert next(a for a in agents if a['pane']=='%0')['board_mission']=='M1',p
 # A same-ID task and unrelated working pane elsewhere cannot keep A running.
 other=mission('beta',owner='elsewhere'); unrelated=pane('unrelated-legacy',tmp/'beta',tag='M1')
 p=project('alpha','--projects')
 assert all(c['name']!='unrelated-legacy' for c in p['missions'][0]['crew']),p
 option(grand,'true')
 assert all(p['project']!='alpha' or not p['missions'] for p in snapshots('--running'))
 option(grand)
 # Resolve the actual original owner root, including first-owner priority;
 # matching only the owner name and the grandchild tag would attach M1 wrongly.
 competing=mission('alpha','M2')
 p=project('alpha','--projects')
 assert next(a for a in flat(p['agents']) if a['pane']==grand)['board_mission']=='',p
 assert not next(m for m in p['missions'] if m['id']=='M1')['tagged_live'],p
 for f in (record,other,competing): f.unlink()
 for pane_id in (middle,grand,unrelated): t('kill-pane','-t',pane_id)
 setup('%0','owner')
 print('PASS: original legacy-owner roots survive filtered intermediate panes')
if case in ('all','foreign_legacy'):
 # Every pane can live outside A: the saved owner, not any cwd/session marker,
 # establishes A's original mission root. Only a real ancestral link restores it.
 option('%0','idle',key='@state')
 owner=pane('foreign-owner',tmp/'beta'); option(owner,'idle',key='@state')
 middle=pane('foreign-middle',tmp/'beta',owner); option(middle,'idle',key='@state')
 grand=pane('foreign-grand',tmp/'beta',middle,'M1')
 record=mission('alpha',owner='foreign-owner'); saved=record.read_bytes()
 for view in ((),('--projects',),('--running',)):
  p=project('alpha',*view)
  assert next(a for a in flat(p['agents']) if a['pane']==grand)['board_mission']=='M1',p
 option(middle,'true')
 for view in ((),('--projects',),('--running',)):
  p=project('alpha',*view); live={a['pane']:a for a in flat(p['agents'])}
  assert grand in live and live[grand]['board_mission']=='M1' and live[grand]['parent']=='-',p
  assert middle not in live and all(a['parent']!=middle for a in live.values()),p
  assert p['missions'][0]['tagged_live'] and p['missions'][0]['owner_live'],p
  assert any(c['name']=='foreign-grand' for c in p['missions'][0]['crew']),p
  text=board(*view); assert 'Stored alpha M1' in text and 'LIVE-foreign-grand' in text,text
 other=mission('beta',owner='elsewhere'); unrelated=pane('foreign-unrelated',tmp/'beta',tag='M1')
 p=project('alpha','--projects')
 assert all(a['pane']!=unrelated for a in flat(p['agents'])),p
 assert all(c['name']!='foreign-unrelated' for c in p['missions'][0]['crew']),p
 # A conflicting ancestor tag must still block recovery, even in the same cwd.
 option(middle,'M2',key='@mission')
 p=project('alpha','--projects'); assert all(a['pane']!=grand for a in flat(p['agents'])),p
 assert all(p['project']!='alpha' or not p['missions'] for p in snapshots('--running'))
 option(middle,'',key='@mission')
 assert any(a['pane']==grand for a in flat(project('alpha','--running')['agents']))
 assert record.read_bytes()==saved
 for pane_id in (owner,middle,grand):
  assert t('display-message','-p','-t',pane_id,'#{pane_current_path}')==str((tmp/'beta').resolve())
  assert t('display-message','-p','-t',pane_id,'#{pane_dead}')=='0'
 option(middle)
 p=project('alpha','--running'); a=next(a for a in flat(p['agents']) if a['pane']==grand)
 assert a['parent']==middle and a['board_mission']=='M1',p
 for f in (record,other): f.unlink()
 for pane_id in (owner,middle,grand,unrelated): t('kill-pane','-t',pane_id)
 setup('%0','owner')
 print('PASS: saved legacy roots recover descendants with no project cwd or session placement')
if case in ('all','links'):
 # Preserve the baseline last-link project assignment and its stored empty peer.
 shared=t('new-session','-d','-s','agents-alpha','-c',str(tmp/'alpha'),'-P','-F','#{pane_id}',str(tmp/'bin/codex'))
 setup(shared,'shared')
 window=t('display-message','-p','-t',shared,'#{window_id}')
 t('new-session','-d','-s','agents-beta',str(tmp/'bin/claude'))
 t('link-window','-s',window,'-t','agents-beta:1')
 t('kill-pane','-t','%0')
 data={p['project']:p for p in snapshots('--projects',cwd=tmp/'beta')}
 assert 'alpha' in data and data['alpha']['agents']==[],data
 assert any(a['name']=='shared' for a in flat(data['beta']['agents'])),data
 option(shared,'true')
 data={p['project']:p for p in snapshots('--projects',cwd=tmp/'beta')}
 assert 'alpha' in data and data['alpha']['agents']==[],data
 assert all(a['name']!='shared' for p in data.values() for a in flat(p['agents'])),data
 option(shared)
 data={p['project']:p for p in snapshots('--projects',cwd=tmp/'beta')}
 assert set(data)=={'alpha','beta'} and data['alpha']['agents']==[],data
 print('PASS: linked unmarked panes preserve genuinely empty stored projects')
PY
