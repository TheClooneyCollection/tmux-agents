#!/usr/bin/env bash
# Local window/pane visibility, live graph projection and independent history.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-board-hidden.XXXXXX")"
sock="tmux-board-hidden-$$"
BOARD_REAL_TMUX="$(command -v tmux)"
export BOARD_REAL_TMUX BOARD_TEST_SOCKET="$sock"
. "$here/tests/helpers/environment.sh"
export XDG_STATE_HOME="$tmp/state"
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/bin" "$tmp/project" "$tmp/elsewhere"
for agent in claude codex; do
  printf '#!/bin/sh\nprintf "stub agent ready\\n"\nexec cat\n' > "$tmp/bin/$agent"
done
chmod +x "$tmp/bin/claude" "$tmp/bin/codex"
"$BOARD_REAL_TMUX" -L "$sock" -f /dev/null new-session -d -s work -x 240 -y 40 -c "$tmp/project" "$tmp/bin/codex"
"$BOARD_REAL_TMUX" -L "$sock" has-session
S="$("$BOARD_REAL_TMUX" -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) echo "ABORT: unsafe socket '$S'"; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0 NO_COLOR=1
"$BOARD_REAL_TMUX" -L "$sock" set -g default-shell /bin/sh
cat > "$tmp/bin/tmux" <<'STUB'
#!/bin/sh
printf '%s\n' "$*" >> "$BOARD_CALLS"
if [ "$1" = show-options ] && [ -n "${BOARD_DELETE_TARGET:-}" ]; then
  "$BOARD_REAL_TMUX" -L "$BOARD_TEST_SOCKET" kill-pane -t "$BOARD_DELETE_TARGET"
fi
exec "$BOARD_REAL_TMUX" -L "$BOARD_TEST_SOCKET" "$@"
STUB
chmod +x "$tmp/bin/tmux"
export PATH="$tmp/bin:$PATH" BOARD_CALLS="$tmp/calls"
python3 - "$here" "$tmp" <<'PY'
import json, os, subprocess, sys, time
from pathlib import Path
here,tmp=map(Path,sys.argv[1:]); repo=tmp/'project'
cli=str(here/'bin/tmux-agents'); real=os.environ['BOARD_REAL_TMUX']; sock=os.environ['BOARD_TEST_SOCKET']
def t(*args): return subprocess.check_output([real,'-L',sock,*args],text=True).strip()
def option(target,key,value=None,scope='p'):
 flags=scope+('u' if value is None else '')
 args=['set-option']+(['-'+flags] if flags else [])+['-t',target,key]
 if value is not None: args.append(value)
 t(*args)
def new(name,parent='-',tag='',directory=repo,session='work'):
 p=t('new-window','-d','-t',session,'-c',str(directory),'-P','-F','#{pane_id}',str(tmp/'bin/codex'))
 setup(p,name,parent,tag)
 return p
def setup(p,name,parent='-',tag=''):
 for k,v in dict(agent='codex-project-'+name,parent=parent,tracked='1',state='working',activity='LIVE-'+name,mission=tag,role='worker').items(): option(p,'@'+k,v)
def board(*args): return subprocess.check_output([cli,'board',*(['--current-all'] if '--json' not in args else []),*args],cwd=repo,text=True)
def snapshot(*args): return json.loads(board('--json',*args))['projects']
def flatten(nodes): return [a for n in nodes for a in [n,*flatten(n['children'])]]
def project(*args): return next(p for p in snapshot(*args) if p['project']=='project')
def visible(*args): return {a['pane']:a for p in snapshot(*args) for a in flatten(p['agents'])}
def check(hidden=(),shown=(),views=((),('--running',),('--projects',))):
 for view in views:
  nodes=visible(*view); terminal=board(*view)
  for p in hidden:
   assert p not in nodes,(view,p,nodes)
   assert 'LIVE-'+names[p] not in terminal,(view,terminal)
  for p in shown:
   assert p in nodes,(view,p,nodes)
   assert 'LIVE-'+names[p] in terminal,(view,terminal)
  assert all(a['parent'] not in hidden for a in nodes.values()),nodes
setup('%0','owner',tag='M1'); owner='%0'
option(owner,'@role','interface')
option(owner,'@state','needs_you')
window=t('display-message','-p','-t',owner,'#{window_id}')
sibling=t('split-window','-h','-t',owner,'-c',str(repo),'-P','-F','#{pane_id}',str(tmp/'bin/codex'))
setup(sibling,'sibling',tag='M1')
child=new('child',owner,'M1'); otherchild=new('cross-cwd',owner,directory=tmp/'elsewhere')
peer=new('peer'); option(peer,'@role','main'); hiddenchild=new('hidden-child',peer)
names={owner:'owner',sibling:'sibling',child:'child',otherchild:'cross-cwd',peer:'peer',hiddenchild:'hidden-child'}
missions=tmp/'state/tmux-agents/missions/project'; missions.mkdir(parents=True)
record=missions/'M1.mission'
record.write_text('id=M1\ntitle=Stored title\ngoal=Stored goal\nowner=codex-project-owner\nstatus=active\ncreated=100\nupdated=200\ndoc=docs/history.md\ndoc-root=repo:docs/history.md\n')
(repo/'docs').mkdir(); (repo/'docs/history.md').write_text('# Historical attachment\n')
log=missions/'M1.log'; log.write_text('100\tcodex-project-owner\tspawn\tspawned child (worker)\n200\tcodex-project-owner\treport\tHISTORY-owner\n')
sessions=tmp/'state/tmux-agents'/sock/'sessions'; sessions.mkdir(parents=True)
(sessions/'a000000000001').write_text(f'name=codex-project-owner\nkind=codex\nrole=interface\nmission=M1\ndir={repo}\nstarted=50\n')
stored={p:p.read_bytes() for p in (record,log,sessions/'a000000000001')}
# Stub processes have started, without invoking either real agent.
for p in names:
 deadline=time.monotonic()+5
 while 'stub agent ready' not in t('capture-pane','-p','-t',p):
  assert time.monotonic()<deadline,'stub did not start'
check(shown=names)
assert project()['missions'][0]['needs_you'] is True
# Effective global and session options must not hide any local location.
t('set-option','-g','@hidden','true'); t('set-option','-gw','@hidden','true')
option('work','@hidden','1',scope='')
check(shown=names)
for value in ('0','false','TRUE','yes','01','true ','1\n'):
 option(owner,'@hidden',value)
 check(shown=(owner,sibling),views=((),))
option(owner,'@hidden','true')
check(hidden=(owner,),shown=(sibling,child,otherchild,peer,hiddenchild))
assert visible()[child]['parent']=='-' and visible()[otherchild]['parent']=='-'
assert otherchild in {a['pane'] for a in flatten(project()['agents'])}
# History, helper capacity and attachment survive, without the pane activity.
m=project()['missions'][0]; crew={c['name']:c for c in m['crew']}
assert m['owner']=='codex-project-owner' and m['title']=='Stored title' and m['goal']=='Stored goal'
assert m['needs_you'] is False,m
assert m['helpers']==1 and m['latest']=='HISTORY-owner' and m['owner_live'] is False and m['tagged_live'] is True
assert crew['codex-project-owner']['activity']=='HISTORY-owner' and crew['codex-project-owner']['status']=='gone'
assert m['docs']==[dict(path='docs/history.md',root='repo',source='set')],m['docs']
assert 'HISTORY-owner' in board('--log','1')
option(hiddenchild,'@hidden','1'); check(hidden=(owner,hiddenchild),shown=(peer,child,otherchild,sibling))
# A local true window beats a pane false; local pane true beats window false.
option(window,'@hidden','true','w'); option(owner,'@hidden','false')
check(hidden=(owner,sibling,hiddenchild),shown=(child,otherchild,peer))
option(window,'@hidden','false','w'); option(owner,'@hidden','1')
check(hidden=(owner,hiddenchild),shown=(sibling,child,otherchild,peer))
option(window,'@hidden','1','w'); option(owner,'@hidden')
check(hidden=(owner,sibling),shown=(child,),views=((),))
option(window,'@hidden',None,'w'); check(hidden=(hiddenchild,),shown=(owner,sibling,child))
# Moving a pane recomputes its own window, including a false pane under true.
otherwindow=t('display-message','-p','-t',peer,'#{window_id}')
option(otherwindow,'@hidden','1','w'); option(sibling,'@hidden','false')
t('join-pane','-h','-s',sibling,'-t',peer)
check(hidden=(sibling,peer,hiddenchild),shown=(owner,child,otherchild))
t('break-pane','-d','-s',sibling)
check(hidden=(peer,hiddenchild),shown=(sibling,owner,child,otherchild))
option(otherwindow,'@hidden',None,'w')
# Linked windows share IDs and only one local-option read per unique ID.
t('new-session','-d','-s','linked',str(tmp/'bin/claude'))
t('link-window','-s',window,'-t','linked:3')
option(window,'@hidden','true','w')
Path(os.environ['BOARD_CALLS']).write_text(''); project()
calls=Path(os.environ['BOARD_CALLS']).read_text().splitlines()
assert sum(c.startswith('list-panes ') for c in calls)==1,calls
assert sum(c.count('board-hidden:w'+window[1:]+':') for c in calls)==1,calls
check(hidden=(owner,),shown=(sibling,child,otherchild,peer))
# Ordinary agents-* sessions obey local markers only.
t('new-session','-d','-s','agents-project','-c',str(repo),str(tmp/'bin/codex'))
ordinary=t('display-message','-p','-t','agents-project','#{pane_id}')
setup(ordinary,'ordinary'); names[ordinary]='ordinary'
check(shown=(ordinary,),views=((),))
option(ordinary,'@hidden','1'); check(hidden=(ordinary,),shown=(child,),views=((),))
# All mission panes hidden: records survive Current/All, Running drops mission.
option(sibling,'@hidden','1'); option(child,'@hidden','1')
check(hidden=(owner,sibling,child,hiddenchild,ordinary),shown=(otherchild,peer))
for view in ((),('--projects',)):
 m=project(*view)['missions'][0]
 assert not m['owner_live'] and not m['tagged_live'] and m['helpers']==1
 assert m['latest']=='HISTORY-owner' and not m['needs_you']
 text=board(*view); assert 'Stored title' in text and 'HISTORY-owner' in text and 'owner gone' not in text,text
assert not project('--running')['missions']
# Mission-level decisions survive without any visible crew.
record.write_text(record.read_text().replace('status=active','status=needs-decision'))
assert project()['missions'][0]['needs_you'] is True
record.write_bytes(stored[record])
# Restore local markers while global/session options remain set.
option(window,'@hidden',None,'w')
for p in (sibling,child,hiddenchild,ordinary): option(p,'@hidden')
check(shown=names)
# Stored empty projects survive, but a shell supported solely by filtered panes does not.
root=missions.parent
(root/'empty').mkdir(); (root/'pane-only').mkdir()
t('new-session','-d','-s','agents-pane-only','-c',str(repo),str(tmp/'bin/codex'))
only=t('display-message','-p','-t','agents-pane-only','#{pane_id}'); setup(only,'only')
assert {'empty','pane-only'} <= {p['project'] for p in snapshot('--projects')}
option(only,'@hidden','true')
projects={p['project'] for p in snapshot('--projects')}
assert 'empty' in projects and 'pane-only' not in projects,projects
# Record-only projects remain visible independently of their former live owners.
option(owner,'@hidden','1')
(root/'history').mkdir()
(root/'history/M2.mission').write_text('id=M2\ntitle=Record only\nowner=codex-project-owner\nstatus=active\ncreated=1\nupdated=2\n')
assert 'history' in {p['project'] for p in snapshot('--projects')}
assert 'history' not in {p['project'] for p in snapshot('--running')}
for p,contents in stored.items(): assert p.read_bytes()==contents,p
for p in names: assert t('display-message','-p','-t',p,'#{pane_dead}')=='0',p
# A pane disappearing between inventory and local reads invalidates the frame;
# the next snapshot recovers without stale or partial live content.
victim=new('vanishing')
os.environ['BOARD_DELETE_TARGET']=victim
try:
 result=subprocess.run([cli,'board','--json'],cwd=repo,text=True,capture_output=True)
 assert result.returncode!=0 and not result.stdout and 'visibility options' in result.stderr,result
finally: del os.environ['BOARD_DELETE_TARGET']
assert victim not in visible()
print('board-hidden: local options, scopes, tree projection and history OK')
PY
