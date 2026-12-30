#!/usr/bin/env bash
# Board dossier contract: mission metadata, history crew, local Git cache and caps.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-board-data.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin"
cat > "$tmp/bin/tmux" <<'STUB'
#!/bin/sh
case "$1" in
 show-option)
  if [ -n "${TEST_MISSING_SOCKET:-}" ] && [ "$3" = @tmux_agents_interface_limit ]; then exec "$BOARD_REAL_TMUX" -S "$TEST_MISSING_SOCKET" "$@"; fi
  case "$*" in *@tmux_agents_interface_limit*) printf '%s\n' "${TEST_HELPER_LIMIT:-}" ;; *) printf 'agents\n' ;; esac ;;
 show-options)
  for arg in "$@"; do
   case "$arg" in
      board-hidden:p*) label="${arg%:*}"; printf '%s:%%%s\n' "$label" "${label#board-hidden:p}" ;;
      board-hidden:w*) label="${arg%:*}"; printf '%s:@%s\n' "$label" "${label#board-hidden:w}" ;;
    esac
  done ;;
 list-panes) cat "$BOARD_FIXTURE" ;;
 *) exit 1 ;;
esac
STUB
cat > "$tmp/bin/git" <<'STUB'
#!/bin/sh
printf '%s\n' "$*" >> "$BOARD_GIT_CALLS"
if [ -n "${BOARD_GIT_FAIL_COMMAND:-}" ]; then
 case "$*" in
  *" $BOARD_GIT_FAIL_COMMAND "*)
   # Individual fallback revisions retain ^{commit}; only fail the batch.
   case "$*" in
    *'^{commit}'*) ;;
    *) case "$BOARD_GIT_FAIL_MODE" in
        exit) exit 1 ;;
        timeout) exec sleep 30 ;;
       esac ;;
   esac ;;
 esac
fi
exec "$BOARD_REAL_GIT" "$@"
STUB
for agent in claude codex; do
  printf '#!/bin/sh\nexit 99\n' > "$tmp/bin/$agent"
done
chmod +x "$tmp/bin/"*
BOARD_REAL_GIT="$(command -v git)"
BOARD_REAL_TMUX="$(command -v tmux)"
export BOARD_REAL_TMUX
export BOARD_REAL_GIT BOARD_GIT_CALLS="$tmp/git-calls" BOARD_FIXTURE="$tmp/panes"
export PATH="$tmp/bin:$PATH" XDG_STATE_HOME="$tmp/state" TMUX=/tmp/dossier-test,1,0 TMUX_PANE=%0 NO_COLOR=1
python3 - "$here" "$tmp" <<'PY'
import json, os, subprocess, sys, time
from pathlib import Path
here, tmp=map(Path,sys.argv[1:])
repo=tmp/'project'; repo.mkdir()
cli=str(here/'bin/tmux-agents')
# The Rust leg runs the unit on the binary; the bash leg has no build, so the module.
def unit(name,module):
 if os.environ.get('TMUX_AGENTS_IMPL')=='rust': return [os.environ['TMUX_AGENTS_RS'],name]
 return ['python3','-S',str(here/'bin'/module)]
def git(*args):
 return subprocess.check_output([os.environ['BOARD_REAL_GIT'],'-C',str(repo),*args],text=True).strip()
def mission(*args):
 return subprocess.check_output([cli,'mission',*args,'--from','claude-project-main'],cwd=repo,text=True).strip()
def board(*args):
 return subprocess.check_output([cli,'board',*(['--current-all'] if '--json' not in args else []),*args],cwd=repo,text=True)
def snapshot():
 return {m['id']:m for m in json.loads(board('--json'))['projects'][0]['missions']}
git('init','-q','-b','main'); git('config','user.name','Test'); git('config','user.email','test@example.com'); git('config','commit.gpgsign','false')
git('commit','-qm','Base','--allow-empty'); base=git('rev-parse','--short=7','HEAD')
git('checkout','-qb','feat/data')
(repo/'docs/decisions').mkdir(parents=True)
(repo/'docs/decisions/choice.md').write_text('chosen\n')
(repo/'docs/guide.md').write_text('guide\n'); (repo/'CHANGELOG.md').write_text('change\n')
git('add','.'); git('commit','-qm','Add dossier docs'); head=git('rev-parse','--short=7','HEAD')
assert mission('add','Dossier','--goal','Explain the work','--branch','feat/data','--worktree',str(repo))=='M1'
(repo/'docs/manual.md').write_text('manual')
mission('set','M1','--doc','docs/manual.md','--doc','docs/guide.md')
mission('log','M1',f'Base {base}; ignore deadbee')
mission('set','M1','--status','needs-decision')
mission('log','M1','Which option?','--kind','decision-request')
mission('add','Legacy')
# One tagged live worker, one closed worker, one log-only author, and an unrelated project M1.
rows=[]
def row(n,name,state,mission_id):
 r=['P',f'%{n}',name,'0','-',state,'-','agents-project','Writing docs',str(repo),'work:0','-','-','@0',f'a{n:012x}','140','','','','','80','0','1','0','-','-','-','-','140','worker',mission_id]
 rows.append(r)
row(0,'codex-project-live','needs_you','M1')
Path(os.environ['BOARD_FIXTURE']).write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
sessions=tmp/'state/tmux-agents/dossier-test/sessions'; sessions.mkdir(parents=True)
(sessions/'a000000000001').write_text(f'name=codex-project-closed\nkind=codex\nrole=reviewer\nmission=M1\ndir={repo}\nstarted=50\nclosed=150\n')
other=tmp/'other'; other.mkdir()
(sessions/'a000000000002').write_text(f'name=codex-other-worker\nkind=codex\nmission=M1\ndir={other}\nclosed=160\n')
ms=snapshot(); m=ms['M1']
assert m['goal']=='Explain the work',m
if os.environ.get('BOARD_DATA_SAMPLE'): Path(os.environ['BOARD_DATA_SAMPLE']).write_text(json.dumps(m,indent=2))
assert m['needs_you'] is True and m['ask']=='Which option?',m
assert {c['sha'] for c in m['commits']}=={head,base},m['commits']
assert all(isinstance(c['time'],int) and c['subject'] for c in m['commits'])
assert {d['path']:d['source'] for d in m['docs']}=={'docs/manual.md':'set','docs/guide.md':'set','docs/decisions/choice.md':'branch','CHANGELOG.md':'branch'},m['docs']
crew={c['name']:c for c in m['crew']}
assert set(crew)=={'codex-project-live','codex-project-closed','claude-project-main'},crew
assert crew['codex-project-live']==dict(name='codex-project-live',short='live',role='worker',kind='codex',status='needs you',first=80,last=140,entries=0,activity='Writing docs'),crew
assert crew['codex-project-closed']['first']==50 and crew['codex-project-closed']['last']==150 and crew['codex-project-closed']['status']=='gone',crew
assert crew['claude-project-main']['entries']==3 and crew['claude-project-main']['activity']=='Which option?',crew
assert ms['M2']['goal']=='' and ms['M2']['docs']==[],ms['M2']
assert all(k in ms['M2'] for k in ('goal','docs','commits','crew','needs_you','ask'))
lines=board().splitlines(); title=next(i for i,s in enumerate(lines) if s.startswith('M1  '))
assert lines[title+1]=='  Explain the work',lines
calls=Path(os.environ['BOARD_GIT_CALLS']); calls.write_text(''); snapshot()
assert not any(' log ' in c or ' show ' in c for c in calls.read_text().splitlines()),calls.read_text()
# A new branch head invalidates cached metadata; a default-branch advance does too.
git('commit','-qm','Second','--allow-empty'); second=git('rev-parse','--short=7','HEAD')
assert second in {c['sha'] for c in snapshot()['M1']['commits']}
git('branch','-f','main','HEAD')
assert {c['sha'] for c in snapshot()['M1']['commits']}=={base}
# Configured dev wins over stable main and origin/HEAD, including cache changes.
git('branch','dev',head)
git('update-ref','refs/remotes/origin/main',git('rev-parse','main'))
git('symbolic-ref','refs/remotes/origin/HEAD','refs/remotes/origin/main')
(repo/'.tmux-agents.conf').write_text('[chain]\nbaseBranch = dev\n')
assert {c['sha'] for c in snapshot()['M1']['commits']}=={base,second}
git('branch','-f','dev','HEAD')
assert {c['sha'] for c in snapshot()['M1']['commits']}=={base}
git('update-ref','refs/remotes/origin/dev',git('rev-parse','dev'))
git('branch','-D','dev')
assert {c['sha'] for c in snapshot()['M1']['commits']}=={base}
(repo/'.tmux-agents.conf').write_text('[chain]\nbaseBranch = missing\n')
assert {c['sha'] for c in snapshot()['M1']['commits']}=={base}
(repo/'.tmux-agents.conf').unlink()
mission('log','M1',f'Completed {second}','--kind','done')
assert {c['sha'] for c in snapshot()['M1']['commits']}=={base,second}
mission('set','M1','--status','active')
rows[0][5]='idle'; Path(os.environ['BOARD_FIXTURE']).write_text('\t'.join(rows[0])+'\n')
assert snapshot()['M1']['needs_you'] is False and snapshot()['M1']['ask']==''
# An old record may point at a worktree that has since disappeared.
missing=tmp/'missing'; missing.mkdir()
mission('set','M1','--worktree',str(missing)); missing.rmdir()
assert snapshot()['M1']['commits']==[]
assert all(d['source']=='set' for d in snapshot()['M1']['docs'])
# Old records outside Git still supply every field with empty Git data.
mission('set','M1','--worktree',str(other))
assert snapshot()['M1']['commits']==[]
# Log paths work for old missions; explicit registration wins over auto detection.
(repo/'docs/old plan.md').write_text('old plan')
mission('log','M1','See `docs/old plan.md`, docs/guide.md and docs/missing.md')
mission('set','M1','--worktree',str(repo))
m=snapshot()['M1']; paths={d['path']:d for d in m['docs']}
assert paths['docs/old plan.md']==dict(path='docs/old plan.md',root='worktree',source='log'),paths
assert paths['docs/guide.md']['source']=='set' and 'docs/missing.md' not in paths,paths
assert json.loads(board('--json'))['projects'][0]['repo']==str(repo.resolve())
messages=sessions.parent/'messages'; messages.mkdir()
for report_id,expires,kind in [('m123456789abc',int(time.time())+604800,'request'),('m123456789abd',1,'note')]:
 (messages/(report_id+'.txt')).write_text('retained report')
 mission('log','M1',json.dumps(dict(report=report_id,summary='Report',time=1,expires=expires,source='report')),'--kind',kind)
assert snapshot()['M1']['latest']=='Report'
assert '· Report' in board('--log','1') and '\"expires\"' not in board('--log','1')
reports=[d for d in snapshot()['M1']['docs'] if d['source']=='report']
assert len(reports)==1 and reports[0]['report']=='m123456789abc',reports
(messages/'m123456789abc.txt').unlink()
assert not any(d['source']=='report' for d in snapshot()['M1']['docs'])
# Linked worktree root is distinct from project.repo and prefers its actual files.
linked=tmp/'linked'; git('worktree','add','-qb','linked',str(linked))
(linked/'docs/worktree.md').write_text('worktree doc')
mission('set','M1','--worktree',str(linked))
mission('log','M1','docs/worktree.md')
assert dict(path='docs/worktree.md',root='worktree',source='log') in snapshot()['M1']['docs']
# More than 50 branch commits never grows the public list beyond its cap.
# Caller is a subfolder; a branch-only document lives in a different worktree.
sub=repo/'sub';sub.mkdir()
subprocess.check_call([cli,'mission','set','M1','--from','claude-project-main','--worktree','../../linked','--doc','../../linked/docs/worktree.md'],cwd=sub)
assert snapshot()['M1']['worktree']==str(linked.resolve())
assert dict(path='docs/worktree.md',root='worktree',source='set') in snapshot()['M1']['docs']
# A same-named repo file must stay rooted at repo even when worktree has it too.
(repo/'docs/worktree.md').write_text('repo copy')
mission('set','M1','--doc','docs/worktree.md')
assert dict(path='docs/worktree.md',root='repo',source='set') in snapshot()['M1']['docs']
# Legacy relative worktrees still resolve relative to repo.
record=tmp/'state/tmux-agents/missions/project/M1.mission'
record.write_text(record.read_text().replace('worktree='+str(linked.resolve()),'worktree=../linked'))
assert dict(path='docs/worktree.md',root='repo',source='set') in snapshot()['M1']['docs']
# New home paths and old parent-relative records both keep the mission readable.
home=tmp/'home';home.mkdir();(home/'plan.md').write_text('# Home plan')
os.environ['HOME']=str(home)
mission('set','M1','--doc','~/plan.md')
with record.open('a') as f:
 f.write('doc=../home/plan.md\ndoc-root=repo:../home/plan.md\n')
docs=snapshot()['M1']['docs']
assert dict(path='~/plan.md',root='repo',source='set') in docs
assert dict(path='../home/plan.md',root='repo',source='set') in docs
assert 'M1' in board()
# A home path without a root marker must expand before repo classification.
(repo/'docs/home-alias.md').write_text('# Home alias')
with record.open('a') as f: f.write('doc=~/../project/docs/home-alias.md\n')
assert dict(path='docs/home-alias.md',root='repo',source='set') in snapshot()['M1']['docs']
mission('set','M1','--worktree',str(repo)); git('branch','-f','main',base)
for n in range(55): git('commit','-qm',f'Bounded {n}','--allow-empty')
assert len(snapshot()['M1']['commits'])==50
mission('set','M1','--goal',''); assert '  Explain the work' not in board()
# Capacity is lifetime usage, shared by show, JSON and terminal even after helpers close.
row(8,'claude-project-interface','idle','M1'); rows[-1][29]='interface'
Path(os.environ['BOARD_FIXTURE']).write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
mission('set','M1','--owner','claude-project-interface')
for text,kind in [('spawned interface (interface)','progress'),('spawned closed-worker (worker)','progress'),('spawned closed-reviewer (reviewer)','progress'),('spawned fake (worker)','decision'),('spawned broken (worker) extra','progress')]:
 mission('log','M1',text,'--kind',kind)
for limit,expected in [('',5),('2',2),('1',1),('0',5),('bad',5),('05',5)]:
 os.environ['TEST_HELPER_LIMIT']=limit
 m=snapshot()['M1']; assert (m['helpers'],m['helper_limit'])==(2,expected),m
 assert f'helpers 2/{expected}' in mission('show','M1')
 interface=next(a for a in m['crew'] if a['name']=='claude-project-interface')
 assert (interface['helpers'],interface['helper_limit'])==(2,expected),interface
 live=next(a for a in json.loads(board('--json'))['projects'][0]['agents'] if a['name']=='claude-project-interface')
 assert (live['helpers'],live['helper_limit'])==(2,expected),live
 label=f'interface (2/{expected} agents)'+(' full' if expected<=2 else '')
 assert label in board(),board()
 if expected==2:
  coloured=subprocess.check_output(unit('board','tmux_agents_board.py'),cwd=repo,text=True,env=dict(os.environ,BOARD_MISSION_DIR=str(tmp/'state/tmux-agents/missions/project'),BOARD_HELPER_LIMIT='2',BOARD_COLOR='1'))
  assert '\x1b[1m (2/2 agents) full\x1b[0m' in coloured,coloured
 assert snapshot()['M2']['helpers']==0
# Owner fallback supports older interfaces without role metadata or a mission tag.
rows[-1][29]=''; rows[-1][30]=''
def save_rows():
 Path(os.environ['BOARD_FIXTURE']).write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
def interface_usage():
 data=json.loads(board('--json'))['projects'][0]
 def flatten(agents):
  return [a for agent in agents for a in [agent,*flatten(agent['children'])]]
 return next(a['helpers'] for a in flatten(data['agents']) if a['name']=='claude-project-interface')
save_rows()
assert interface_usage()==2
assert 'interface (2/5 agents)' in board()
# The newest mission is visited first. Untagged owners keep that first match;
# tagged panes always use their own mission, whether visited first or last.
mission('set','M2','--owner','claude-project-interface')
for mid,created in [('M1',1),('M2',2)]:
 path=tmp/f'state/tmux-agents/missions/project/{mid}.mission'
 path.write_text('\n'.join(f'created={created}' if line.startswith('created=') else line for line in path.read_text().splitlines())+'\n')
assert interface_usage()==0
assert 'interface (0/5 agents)' in board()
rows[-1][29]='interface'
for tag,expected in [('M1',2),('M2',0)]:
 rows[-1][30]=tag; save_rows()
 assert interface_usage()==expected,(tag,interface_usage())
 assert f'interface ({expected}/5 agents)' in board()
# A real tmux query against a nonexistent socket must silently use the default.
os.environ['TEST_MISSING_SOCKET']=str(tmp/'nonexistent-socket')
for args,expected in [([*unit('mission','tmux_agents_mission.py'),'--limit'],'5'),
                      ([*unit('mission','tmux_agents_mission.py'),'usage',str(record.with_suffix('.log'))],'2 5'),
                      ([cli,'mission','show','M1','--from','claude-project-main'],'helpers 2/5'),
                      ([cli,'board','--json'],'"helper_limit":5')]:
 result=subprocess.run(args,cwd=repo,text=True,capture_output=True)
 assert result.returncode==0 and not result.stderr,result
 assert expected in result.stdout,result
os.environ.pop('TEST_MISSING_SOCKET')
# No mission-module processes for a snapshot with no mission records.
import shutil
real_python=shutil.which('python3')
python_stub=tmp/'bin/python3'
python_stub.write_text('#!/bin/sh\ncase "$2" in */tmux_agents_mission.py) echo "$3" >>"$MISSION_PROBES" ;; esac\nexec '+real_python+' "$@"\n')
python_stub.chmod(0o755)
probes=tmp/'mission-probes'
try:
 env=dict(os.environ,MISSION_PROBES=str(probes),XDG_STATE_HOME=str(tmp/'empty-state'))
 subprocess.run([cli,'board','--json'],cwd=repo,env=env,check=True,capture_output=True)
 assert not probes.exists(),probes.read_text()
 env['XDG_STATE_HOME']=os.environ['XDG_STATE_HOME']
 subprocess.run([cli,'board','--json'],cwd=repo,env=env,check=True,capture_output=True)
 assert not probes.exists(),probes.read_text()
finally:
 python_stub.unlink()
# Handwritten continuation records exercise consumers without mission allocation.
mission_dir=record.parent
for mid,created in [('M85',10),('M85-10',40),('M85-2',30),('M85-1',20),('M9',9)]:
 (mission_dir/(mid+'.mission')).write_text(f'id={mid}\ntitle=Family {mid}\nowner=absent\nstatus=active\ncreated={created}\nupdated={created}\n')
 (mission_dir/(mid+'.log')).write_text(f'{created}\tworker\tprogress\tProgress {mid}\n')
for mid in ['M85-0','M85-01','M85-1-2','M0-1']:
 (mission_dir/(mid+'.mission')).write_text(f'id={mid}\ntitle=Invalid\nowner=absent\nstatus=active\ncreated=50\nupdated=50\n')
(mission_dir/'M85-3.mission').write_text('id=M85-4\ntitle=Mismatch\nowner=absent\nstatus=active\ncreated=50\nupdated=50\n')
ms=snapshot()
assert list(ms)[:5]==['M85','M85-1','M85-2','M85-10','M9'],list(ms)
assert not any(mid in ms for mid in ['M85-0','M85-01','M85-1-2','M0-1','M85-3','M85-4']),ms
assert ms['M85-1']['latest']=='Progress M85-1'
text=board()
assert text.index('M85  ')<text.index('M85-1  ')<text.index('M85-2  ')<text.index('M85-10  '),text
assert 'Progress M85-1' in text
print('PASS: continuation IDs, numeric family ordering, logs and malformed record rejection')
print('PASS: tagged mission priority, first owner match, legacy role fallback and quiet helper failures')
print('PASS: shared helper capacity, configured/default limits, full and historical helpers')
print('PASS: board goal, docs, commits, crew, decisions, cache invalidation and bounds')
PY
python3 "$here/tests/helpers/board-git.py" "$here" "$tmp"
