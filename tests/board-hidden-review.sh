#!/usr/bin/env bash
# Hidden snapshot review regressions: option framing, documents, tags and links.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-board-hidden-review.XXXXXX")"
sock="tmux-board-hidden-review-$$"
BOARD_REAL_TMUX="$(command -v tmux)"
export BOARD_REAL_TMUX
unset TMUX TMUX_PANE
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
import importlib.util, json, os, subprocess, sys, time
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
def board(*args,cwd=None): return subprocess.check_output([cli,'board',*args],cwd=cwd or tmp/'alpha',text=True)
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
 spec=importlib.util.spec_from_file_location('board_serve',here/'bin/tmux-agents-board-serve.py')
 web=importlib.util.module_from_spec(spec); spec.loader.exec_module(web)
 def document():
  p=project('alpha','--projects',cwd=tmp/'beta'); m=p['missions'][0]
  assert p['repo']==str((tmp/'alpha').resolve()),p
  return web.registered_document(p,m,dict(path=['review.md'],root=['repo']))[1]
 assert 'historical document' in document()
 option('%0','true')
 assert 'historical document' in document()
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
