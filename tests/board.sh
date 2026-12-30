#!/usr/bin/env bash
# Board groups, shared states, saved model arguments and single-snapshot budget.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
. "$here/tests/helpers/environment.sh"
# The Rust leg renders with the binary; the bash leg has no build, so the module.
if [ "${TMUX_AGENTS_IMPL:-}" = rust ]; then TEST_BOARD_RENDER="$TMUX_AGENTS_RS"$'\tboard'
else TEST_BOARD_RENDER=python3$'\t-S\t'"$here/bin/tmux_agents_board.py"; fi
export TEST_BOARD_RENDER
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-board.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/state/tmux-agents/test/sessions" "$tmp/state/tmux-agents/missions/project"
BOARD_REAL_TMUX="$(command -v tmux)"
export BOARD_REAL_TMUX
BOARD_REAL_GIT="$(command -v git)"
export BOARD_REAL_GIT
mkdir -p "$tmp/project"
"$BOARD_REAL_GIT" -C "$tmp/project" init -q
"$BOARD_REAL_GIT" -C "$tmp/project" -c user.name=Test -c user.email=test@example.com commit -qm initial --allow-empty
"$BOARD_REAL_GIT" -C "$tmp/project" worktree add -qb linked "$tmp/linked" >/dev/null
cd "$tmp/project"
export XDG_STATE_HOME="$tmp/state" TMUX=/tmp/test,1,0 TMUX_PANE=%0
unset TMUX_AGENTS_PREFIX
export NO_COLOR=1
export BOARD_FIXTURE="$tmp/panes" BOARD_CALLS="$tmp/calls" BOARD_GIT_CALLS="$tmp/git-calls"
export BOARD_FAIL_ONCE="$tmp/fail-once"
cat > "$tmp/bin/tmux" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$BOARD_CALLS"
if [ "$1" = show-option ]; then printf 'agents\n'; exit 0; fi
if [ "$1" = show-options ]; then
  [ "${BOARD_OPTIONS_FAIL:-0}" != 1 ] || exit 1
  [ "${BOARD_OPTIONS_PARTIAL:-0}" != 1 ] || exit 0
  for arg in "$@"; do
    case "$arg" in
      board-hidden:p*) label="${arg%:*}"; printf '%s:%%%s\n' "$label" "${label#board-hidden:p}" ;;
      board-hidden:w*) label="${arg%:*}"; printf '%s:@%s\n' "$label" "${label#board-hidden:w}" ;;
    esac
  done
  exit 0
fi
[ "$1" = list-panes ] || exit 1
if [ -f "$BOARD_FAIL_ONCE" ]; then rm "$BOARD_FAIL_ONCE"; exit 1; fi
cat "$BOARD_FIXTURE"
STUB
cat > "$tmp/bin/git" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$BOARD_GIT_CALLS"
# An empty top level leaves the project name empty in both implementations.
if [ "${BOARD_NO_PROJECT:-0}" = 1 ] && [ "${!#}" = --show-toplevel ]; then echo; exit 0; fi
exec "$BOARD_REAL_GIT" "$@"
STUB
chmod +x "$tmp/bin/tmux" "$tmp/bin/git"
export PATH="$tmp/bin:$PATH"
python3 - "$tmp" <<'PY'
import sys,base64
from pathlib import Path
p=Path(sys.argv[1])
rows=[]
def row(n,name,parent='-',state='working',perm='-',tracked='1',project='project',dead='0',width='140',waiting='-'):
 rows.append(['P','%'+str(n),name,dead,perm,state,parent,'agents-'+project,'report-'+str(n),str(p/'project'),'work:0','-',waiting,'@0','a%012x'%n,'','','','','','','0',tracked,'0','-','-','-','-',width,'40'])
row(0,'claude-project-owner',parent='%9',state='idle')
row(9,'claude-project-main',state='idle')
row(1,'codex-project-child','%0',state='done')
row(2,'codex-project-grand','%1',state='needs_you')
row(3,'codex-project-free',state='idle')
row(4,'codex-project-permission','%0',perm='123')
row(5,'tool-project-untracked',tracked='0')
row(6,'codex-other-outside',project='other')
row(7,'codex-project-dead',dead='1')
row(8,'codex-project-message','%0',waiting='123')
row(15,'codex-project-working','%0')
rows[-1][8]='report-15 汉字 e\u0301 \x01 control'
row(16,'codex-project-idle','%0',state='idle')
row(17,'codex-project-needs','%0',state='needs_you')
row(18,'codex-project-free-working')
row(19,'codex-project-free-permission',perm='123')
# A direct child remains unassigned when it works in another directory.
row(10,'claude-project-designer','%9',state='idle')
rows[-1][7]='work'; rows[-1][9]=str(p/'elsewhere')
# A visible worktree pane shares the main repository's project.
row(13,'codex-project-linked',state='idle')
rows[-1][7]='work'; rows[-1][9]=str(p/'linked')
# Mission ownership follows pane links regardless of child cwd or session.
row(11,'claude-project-interface', '%9',state='idle')
row(12,'codex-project-worker','%11',state='idle')
rows[-1][7]='work'; rows[-1][9]=str(p/'elsewhere')
# An unreadable pane cwd must not inherit the board process's PWD.
row(14,'codex-project-empty-path',state='idle')
rows[-1][7]='work'; rows[-1][9]=''
(p/'panes').write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
a=base64.b64encode(b'--model\0test-model\0').decode()
(p/'state/tmux-agents/test/sessions/a000000000001').write_text('kind=codex-profile\ncli_args='+a+'\n')
missions=p/'state/tmux-agents/missions/project'
(missions/'M3.mission').write_text('id=M3\ntitle=Mission=title\nowner=claude-project-owner\nstatus=active\ncreated=1794891235\nupdated=1794892931\nbranch=feat/board\nfuture=ignored\n')
(missions/'M4.mission').write_text('id=M4\ntitle=Offline\nowner=claude-project-interface\nstatus=design\ncreated=1794891234\nupdated=1794892931\n')
(missions/'M10.mission').write_text('id=M10\ntitle=Later\nowner=absent-owner\nstatus=done\ncreated=1794891234\nupdated=1794892931\n')
(missions/'board.md').write_text('| M99 | Ignore legacy | claude-project-owner | active | today |\n')

PY
# Large linked inventories keep one enumeration and bounded option clients;
# vanished targets or truncated collections must never publish a partial frame.
python3 - "$here/bin/tmux-agents" "$tmp" <<'OPTIONS'
import json, os, subprocess, sys
from pathlib import Path
cli,tmp=sys.argv[1],Path(sys.argv[2]); fixture=tmp/'panes'; calls=tmp/'calls'
original=fixture.read_text()
try:
 rows=[]
 for n in range(140):
  r=original.splitlines()[0].split('\t'); r[1]=f'%{n}'; r[2]=f'codex-project-batch-{n}'; r[6]='-'
  rows.extend([r,r])  # linked-window inventory repeats both IDs
 fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
 calls.write_text('')
 subprocess.check_output([cli,'board','--json'],text=True)
 commands=calls.read_text().splitlines()
 assert sum(c.startswith('list-panes ') for c in commands)==1,commands
 batches=[c for c in commands if c.startswith('show-options ')]
 assert len(batches)==3 and all(c.count('board-hidden:')<=64 for c in batches),batches
 assert sum(c.count('board-hidden:') for c in batches)==141,batches
 for failure in ('BOARD_OPTIONS_FAIL','BOARD_OPTIONS_PARTIAL'):
  result=subprocess.run([cli,'board','--json'],env=dict(os.environ,**{failure:'1'}),text=True,capture_output=True)
  assert result.returncode!=0 and not result.stdout,(failure,result)
finally:
 fixture.write_text(original); calls.write_text('')
OPTIONS
"$here/bin/tmux-agents" board --current-all > "$tmp/out"
grep -Eq '^M3  Mission=title  active · [0-9]+[smhd] ago$' "$tmp/out"
grep -Fq '  ○ owner  claude · default  idle' "$tmp/out"
grep -Fq '    ✓ child  codex-profile · test-model  done' "$tmp/out"
grep -Fq '      ◆ grand  codex · default  needs you' "$tmp/out"
grep -Fq 'permission  codex · default  permission' "$tmp/out"
grep -Fq 'message  codex · default  message waiting' "$tmp/out"
grep -Fq 'untracked  tool · default  -' "$tmp/out"
if grep -Fq 'owner absent-owner' "$tmp/out"; then echo 'FAIL done owner warning'; exit 1; fi
grep -Fq 'free  codex · default  idle' "$tmp/out"
[ "$(grep -Fc 'owner  claude · default' "$tmp/out")" = 1 ]
if grep -Eq 'empty-path|outside|dead  codex' "$tmp/out"; then echo 'FAIL foreign/dead agent'; exit 1; fi
[ "$(grep -c '^list-panes ' "$tmp/calls")" = 1 ]
[ "$(grep -c '^show-option ' "$tmp/calls")" = 2 ]
grep -q '^list-panes -a -F ' "$tmp/calls"
if grep -q 'M99' "$tmp/out"; then echo 'FAIL legacy board read'; exit 1; fi
[ "$(grep '^M[0-9]' "$tmp/out" | cut -d ' ' -f 1 | tr '\n' ' ')" = 'M3 M10 M4 ' ]
# Worktree invocation reads exactly the CLI's main-project records.
(
 cd "$tmp/linked"
 "$here/bin/tmux-agents" mission show M3 --from test > "$tmp/mission-out"
 TMUX_PANE=%13 "$here/bin/tmux-agents" board --current-all > "$tmp/linked-out"
)
grep -Fq 'Mission=title' "$tmp/mission-out"
grep -Fq "M3  Mission=title  active" "$tmp/linked-out"
python3 - "$tmp/out" <<'GROUPS'
from pathlib import Path
import sys
s=Path(sys.argv[1]).read_text()
assert 'designer  claude · default' in s.split('unassigned')[1], s
assert 'linked  codex · default' in s.split('unassigned')[1], s
assert 'Owner:' not in s, s
children=[line.split()[1] for line in s.splitlines() if line.startswith('    ') and not line.startswith('      ')][:6]
assert children == ['permission', 'message', 'needs', 'working', 'idle', 'child'], children
roots=[line.split()[1] for line in s.split('▸ unassigned')[1].splitlines() if line.startswith('  ') and not line.startswith('    ')]
assert roots == ['free-permission', 'free-working', 'main', 'free', 'untracked', 'linked'], roots
m4=s.split('M4  ')[1].split('▸ unassigned')[0]
assert '  ○ interface  claude · default' in m4, m4
assert '    ○ worker  codex · default' in m4, m4
GROUPS
# Mission tags separate assigned helpers from main and from each other's trees.
python3 - "$here/bin/tmux-agents" "$tmp" <<'TAGS'
import json, subprocess, sys
from pathlib import Path
cli, tmp=sys.argv[1],Path(sys.argv[2])
fixture=tmp/'panes'; original=fixture.read_text()
mission=tmp/'state/tmux-agents/missions/project/M3.mission'; original_mission=mission.read_text()
rows=[r.split('\t') for r in original.splitlines()]
for r in rows:
 r.append('')
 if r[1]=='%9': r[29]='main'
 if r[1]=='%0': r[30]='M3'; r[29]='worker'
 if r[1]=='%4': r[30]='M3'; r[29]='runner'
def save(): fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
def board(*args): return subprocess.check_output([cli,'board','--current-all',*args],text=True)
def section(text, heading): return text.split(heading,1)[1].split('\nM',1)[0].split('\n▸',1)[0]
def flat(nodes): return [a for n in nodes for a in [n,*flat(n['children'])]]
save()
mission.write_text(original_mission.replace('owner=claude-project-owner','owner=claude-project-main'))
s=board()
attached=section(s,'M3  ')
assert 'owner  claude' in attached and 'permission  codex' in attached,s
assert 'main  claude' not in attached,s
assert 'owner  claude' not in section(s,'▸ pinned'),s
assert s.count('owner  claude')==s.count('⚠ permission  codex')==1,s
data=json.loads(board('--json'))['projects'][0]
nodes=flat(data['agents'])
assert len({a['pane'] for a in nodes})==len(nodes),nodes
roots={a['pane']:a for a in data['agents']}
child=next(a for a in roots['%0']['children'] if a['pane']=='%4')
assert roots['%0']['mission']==child['mission']=='M3',roots
assert roots['%0']['board_mission']==child['board_mission']=='M3',roots
assert '%4' not in roots,roots
assert next(a for a in nodes if a['pane']=='%9')['board_mission']=='',nodes
# Folded tagged roots contribute only to their mission, even when nested.
saved_rows=[r.copy() for r in rows]
for n,parent in [(80,'%9'),(81,'%80')]:
 r=rows[0].copy()
 r[1]='%'+str(n); r[2]='codex-project-tagged'+str(n)
 r[5]='done'; r[6]=parent; r[14]='-'; r[29]='worker'; r[30]='M3'
 rows.append(r)
save()
folded=board()
assert '✓ 2 done' in section(folded,'M3  '),folded
assert '✓ 2 done' not in section(folded,'▸ pinned'),folded
assert 'tagged80' not in folded and 'tagged81' not in folded,folded
expanded=subprocess.check_output(__import__('os').environ['TEST_BOARD_RENDER'].split('\t'),text=True,env=dict(__import__('os').environ,BOARD_SHOW_DONE='1',BOARD_MISSION_DIR=str(mission.parent)))
assert expanded.count('tagged80  codex')==expanded.count('tagged81  codex')==1,expanded
assert 'tagged80  codex' in section(expanded,'M3  '),expanded
tagged_json=flat(json.loads(board('--json'))['projects'][0]['agents'])
assert len({a['pane'] for a in tagged_json})==len(tagged_json),tagged_json
assert all(a['board_mission']=='M3' for a in tagged_json if a['pane'] in ('%80','%81')),tagged_json
# Same-mission tags preserve a done interface above two active workers in every view.
fold_rows=[r.copy() for r in rows]
worker=rows[-1].copy(); worker[1]='%82'; worker[2]='codex-project-tagged82'
rows.append(worker)
for parent_state,state,perm,waiting in [('done','working','-','-'),('done','needs_you','-','-'),('done','done','123','-'),('done','done','-','123'),('idle','working','-','-')]:
 for r in rows:
  if r[1]=='%80': r[5]=parent_state
  if r[1] in ('%81','%82'): r[5]=state; r[4]=perm; r[12]=waiting
 save()
 for view in [(),('--running',),('--projects',)]:
  text=section(board(*view),'M3  ')
  assert ('  ✓ tagged80  codex' if parent_state=='done' else '  ○ tagged80  codex') in text,text
  assert all(any(line.startswith('    ') and f'tagged{n}  codex' in line for line in text.splitlines()) for n in (81,82)),text
  assert '✓ 1 done' not in text and '✓ 2 done' not in text,text
  project=next(p for p in json.loads(board('--json',*view))['projects'] if p['project']=='project')
  parent=next(a for a in project['agents'] if a['pane']=='%80')
  assert {a['pane'] for a in parent['children']}=={'%81','%82'},parent
rows=fold_rows; save()
# An unfinished all-done mission keeps its newest report, including a nested child.
active_rows=[r.copy() for r in rows]
for r in rows:
 r[5]='done'; r[4]='-'; r[12]='-'; r[22]='1'; r[15]='100'
 if r[1]=='%2': r[15]='300'; r[8]='plan ready, waiting for user'
save()
last=section(board(),'M3  ')
assert 'grand  codex' in last and 'plan ready, waiting for user' in last,last
assert 'owner  claude' not in last and 'tagged80' not in last,last
all_done=json.loads(board('--json'))['projects'][0]
assert [a['pane'] for a in flat(all_done['agents']) if a['keep_done'] and a['board_mission']=='M3']==['%2'],all_done
# Show-done still reveals every row.
shown=subprocess.check_output(__import__('os').environ['TEST_BOARD_RENDER'].split('\t'),text=True,env=dict(__import__('os').environ,BOARD_SHOW_DONE='1',BOARD_MISSION_DIR=str(mission.parent)))
assert 'tagged80  codex' in shown and 'owner  claude' in shown,shown
# Any non-done sibling restores ordinary folding, including user attention.
for state in ['working','needs_you','idle']:
 for r in rows:
  if r[1]=='%80': r[5]=state
 save()
 assert 'grand  codex' not in section(board(),'M3  '),board()
 assert not any(a['keep_done'] for a in flat(json.loads(board('--json'))['projects'][0]['agents']) if a['board_mission']=='M3')
# A single done agent is visible without a redundant count.
rows=[r for r in rows if r[1] in ['%9','%80']]
rows[-1][5]='done'; save()
one=section(board(),'M3  ')
assert 'tagged80  codex' in one and '✓ 1 done' not in one,one
mission.write_text(mission.read_text().replace('status=active','status=done'))
assert 'tagged80  codex' not in section(board(),'M3  ')
assert not any(a['keep_done'] for a in flat(json.loads(board('--json'))['projects'][0]['agents']) if a['board_mission']=='M3')
mission.write_text(original_mission.replace('owner=claude-project-owner','owner=claude-project-main'))
rows=active_rows; save()
# A separately attached active child must not unfold its done parent.
rows[-1][5]='working'; rows[-1][30]='M4'; save()
separate=board()
assert 'tagged80' not in separate and '✓ 1 done' in section(separate,'M3  '),separate
assert 'tagged81' in section(separate,'M4  '),separate
rows=saved_rows; save()
# A missing responsible owner does not warn while tagged agents are live.
mission.write_text(original_mission.replace('owner=claude-project-owner','owner=absent'))
assert 'owner gone' not in section(board(),'M3  ')
assert 'M3  ' in board('--running')
# Tags use the project as well as the ID; another project's M3 stays outside.
for r in rows:
 if r[1]=='%6': r[30]='M3'
save()
assert 'outside  codex' not in section(board(),'M3  ')
# A done mission never attaches tagged panes, in terminal or JSON.
mission.write_text(mission.read_text().replace('status=active','status=done'))
assert 'owner  claude' not in section(board(),'M3  ')
assert all(a['board_mission']!='M3' for a in flat(json.loads(board('--json'))['projects'][0]['agents']))
# No tags: legacy owner fallback remains, but main and differently tagged owners do not attach.
for r in rows: r[30]=''
save(); mission.write_text(original_mission)
assert 'owner  claude' in section(board(),'M3  ')
mission.write_text(original_mission.replace('owner=claude-project-owner','owner=claude-project-main'))
assert 'main  claude' not in section(board(),'M3  ')
assert 'owner gone' not in section(board(),'M3  ')
mission.write_text(original_mission)
for r in rows:
 if r[1]=='%0': r[30]='M4'
save()
assert 'owner  claude' not in section(board(),'M3  ')
assert 'owner  claude' in section(board(),'M4  ')
assert 'owner gone' not in section(board(),'M3  ')
assert next(a for a in flat(json.loads(board('--json'))['projects'][0]['agents']) if a['pane']=='%0')['board_mission']=='M4'
fixture.write_text(original); mission.write_text(original_mission)
TAGS
# Exercise the renderer contract directly; the CLI owns terminal colour policy.
python3 - "$here/bin" "$tmp" <<'COLOUR'
import os, re, subprocess, sys, unicodedata
from pathlib import Path
here, tmp = map(Path, sys.argv[1:])
env = dict(os.environ, BOARD_MISSION_DIR=str(tmp/'state/tmux-agents/missions/project'))
sgr = re.compile(r'\x1b\[[0-9;]*m')
def render(width, colour, spin):
    rows=[r.split('\t') for r in (tmp/'panes').read_text().splitlines()]
    for row in rows: row[28]=str(width)
    (tmp/'panes').write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
    return subprocess.check_output(os.environ['TEST_BOARD_RENDER'].split('\t'),
        env=dict(env, BOARD_COLOR=str(colour), BOARD_SPIN=str(spin))).decode()
for width in (2, 8, 24, 45, 140):
    plain=render(width, 0, 0)
    coloured=render(width, 1, 0)
    assert '\x1b[' in coloured, (width, coloured)
    assert sgr.sub('', coloured) == plain, (width, coloured, plain)
    assert render(width, 0, 1) == plain
    assert all(sum(0 if unicodedata.combining(c) else 2 if unicodedata.east_asian_width(c) in ('W','F') else 1 for c in line)<=width for line in plain.splitlines()), (width, plain)
plain=render(140, 0, 0)
spinning=render(140, 1, 1)
assert spinning.count('\x01') == 2, spinning
assert sgr.sub('', spinning).replace('\x01', '⠿') == plain
assert '⠿ working  codex · default  report-15' in plain, plain
assert '\x1b[1;97;41m⚠' in spinning
assert '\x1b[1;30;48;5;214mneeds you' in spinning
assert '\x1b[38;5;245mcodex · default' in spinning
COLOUR
# Completion history, missing owners, collision-safe names and a pinned main.
python3 - "$here/bin/tmux-agents" "$tmp" <<'UX'
import os, subprocess, sys
from pathlib import Path
cli, tmp = sys.argv[1], Path(sys.argv[2])
missions=tmp/'state/tmux-agents/missions/project'
fixture=tmp/'panes'
original=fixture.read_text()
def board(*args):
    return subprocess.check_output([cli, 'board', '--current-all', *args], text=True)
for n in range(20,25):
    (missions/f'M{n}.mission').write_text(f'id=M{n}\ntitle=Completed {n}\nowner=claude-project-offline\nstatus=done\ncreated={n}\nupdated={n}\n')
    # Completion time, not creation or update time, determines expansion.
    (missions/f'M{n}.log').write_text(f'{100-n}\tauthor\tdone\tLanded {n} on main\n200\tauthor\tprogress\tLater progress\n')
(missions/'M10.log').write_text('1\tauthor\tdone\tOld outcome\n300\tauthor\tdone\tLanded f7db584 on main; CI run 44076283133\n400\tauthor\tprogress\tAfter done\n')
for n, status in enumerate(('design','plan-ready','active','needs-decision','ready-to-push'),30):
    (missions/f'M{n}.mission').write_text(f'id=M{n}\ntitle=Offline {status}\nowner=claude-project-missing\nstatus={status}\ncreated={n}\nupdated={n}\n')
    (missions/f'M{n}.log').write_text('1\tauthor\tprogress\tFirst\n2\tauthor\tdecision\tLatest decision\n')
s=board()
assert '✓ Landed f7db584 on main; CI run 44076283133' in s, s
assert 'Old outcome' not in s and 'After done' not in s, s
assert '… 3 earlier done: M24, M23, M22' in s, s
assert 'M20  Completed' in s and 'M21  Completed' in s, s
assert s.count('⚠ owner gone (missing) · last: Latest decision')==5, s
assert 'reopen:' not in s and 'not live' not in s, s
coloured=subprocess.check_output(os.environ['TEST_BOARD_RENDER'].split('\t'),
    env=dict(os.environ, BOARD_MISSION_DIR=str(missions), BOARD_COLOR='1', BOARD_SPIN='0'), text=True)
assert '\x1b[38;5;240m  ✓ Landed f7db584' in coloured, coloured
assert '\x1b[1;30;48;5;214m  ⚠ owner gone (missing)' in coloured, coloured
all_s=board('--all')
assert 'earlier done' not in all_s, all_s
assert all(f'M{n}  Completed {n}' in all_s for n in range(20,25)), all_s
assert '--all' in board('--help')
# An absent log contributes no extra outcome line.
(missions/'M10.log').unlink()
assert 'Landed f7db584' not in board(), board()
rows=[r.split('\t') for r in original.splitlines()]
for r in rows:
    r[29]='main' if r[1]=='%9' else ''
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
s=board()
assert s.index('▸ pinned')<s.index('M3  '), s
pinned=s.split('▸ pinned')[1].split('\nM')[0]
assert 'main  claude · default' in pinned and 'designer  claude · default' in pinned, s
assert 'owner  claude · default' not in pinned, s
assert 'interface (0/5 agents)  claude · default' not in pinned, s
assert 'worker  codex · default' not in pinned, s
def section(text, heading):
    return text.split(heading, 1)[1].split('\nM', 1)[0].split('\n▸', 1)[0]
assert 'owner  claude · default' in section(s, 'M3  '), s
assert 'grand  codex · default' in section(s, 'M3  '), s
assert 'interface (0/5 agents)  claude · default' in section(s, 'M4  '), s
assert 'worker  codex · default' in section(s, 'M4  '), s
assert s.count('worker  codex · default') == 1, s
assert s.count('owner  claude · default')==1, s
# Fold completed subtrees, retain connected ancestors and the pinned main.
fold_saved=fixture.read_text()
fold_rows=[r.split('\t') for r in fold_saved.splitlines()]
for r in fold_rows:
    if r[1]=='%9': r[5]='done'
for n,parent in [(80,'%9'),(81,'%80'),(82,'-'),(83,'-'),(84,'-')]:
    r=fold_rows[0].copy()
    r[1]='%'+str(n); r[2]='codex-project-finished'+str(n)
    r[5]='done';r[6]=parent;r[14]='-';r[29]='main' if n==84 else '';fold_rows.append(r)
fixture.write_text('\n'.join('\t'.join(r) for r in fold_rows)+'\n')
folded=board()
assert '✓ main  claude · default  done' in folded,folded
assert '✓ child  codex-profile · test-model  done' in folded and 'grand  codex' in folded,folded
assert folded.count('✓ 2 done')==2,folded
assert 'finished84  codex · default  done' in folded,folded
assert 'finished80' not in folded and 'finished82' not in folded,folded
assert 'free  codex · default  idle' in folded,folded
import json
snapshot=json.loads(board('--json'))
def flatten(items):
    return [a for item in items for a in [item,*flatten(item['children'])]]
assert len([a for a in flatten(snapshot['projects'][0]['agents']) if 'finished' in a['name']])==5,snapshot
fixture.write_text(fold_saved)

assert 'main  claude · default' not in s.split('▸ unassigned')[1], s
# Stop at mission owners deeper in the pinned tree, retaining their non-owner parent.
for r in rows:
    if r[1]=='%11': r[6]='%10'
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
s=board()
assert 'designer  claude · default' in section(s, '▸ pinned'), s
assert 'interface (0/5 agents)  claude · default' not in section(s, '▸ pinned'), s
assert 'worker  codex · default' in section(s, 'M4  '), s
# Done missions never claim live owner trees, whether folded or expanded.
mission4=(missions/'M4.mission').read_text()
(missions/'M4.mission').write_text(mission4.replace('status=design', 'status=done'))
(missions/'M4.log').write_text('1\tauthor\tdone\tInterface delivered\n')
s=board()
assert 'M4  Offline' not in s, s
assert 'interface (0/5 agents)  claude · default' in section(s, '▸ pinned'), s
assert 'worker  codex · default' in section(s, '▸ pinned'), s
for args in [('--all',), ()]:
    if not args:
        # A recent completion is displayed even without --all.
        (missions/'M4.log').write_text('1000\tauthor\tdone\tInterface delivered\n')
    s=board(*args)
    assert 'interface (0/5 agents)  claude · default' in section(s, '▸ pinned'), s
    mission_section=section(s, 'M4  ')
    assert '✓ Interface delivered' in mission_section, s
    assert 'interface (0/5 agents)  claude · default' not in mission_section, s
    assert 'worker  codex · default' not in mission_section, s
    assert s.count('worker  codex · default') == 1, s
# Without pinned main, the same live tree is unassigned; an unfinished parent
# mission can also contain it. Completing M4 must not hide or duplicate it.
pinned_rows=fixture.read_text()
for r in rows:
    if r[1]=='%9': r[29]=''
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
s=board('--all')
assert 'interface (0/5 agents)  claude · default' in section(s,'▸ unassigned'),s
assert 'worker  codex · default' not in section(s,'M4  '),s
for r in rows:
    if r[1]=='%11': r[6]='%0'
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
s=board('--all')
assert 'interface (0/5 agents)  claude · default' in section(s,'M3  '),s
assert 'worker  codex · default' not in section(s,'M4  '),s
assert s.count('worker  codex · default')==1,s
fixture.write_text(pinned_rows)
rows=[r.split('\t') for r in pinned_rows.splitlines()]
(missions/'M4.mission').write_text(mission4)
(missions/'M4.log').unlink()
# Same suffix across different agents must remain unambiguous.
for r in rows:
    if r[1]=='%3': r[2]='codex-project-owner'
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
s=board()
assert 'claude-project-owner  claude' in s and 'codex-project-owner  codex' in s, s
# If every live agent belongs to main, omit the empty unassigned section.
rows=[r for r in rows if r[1] in ('%9','%0','%1','%2')]
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
assert 'unassigned' not in board(), board()
# Outcomes and attention lines obey the same terminal width budget.
for r in rows: r[28]='45'
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
assert all(len(line)<=45 for line in board('--all').splitlines())
fixture.write_text(original)
for n in list(range(20,25))+list(range(30,35)):
    (missions/f'M{n}.mission').unlink()
    (missions/f'M{n}.log').unlink()
UX
# Cross-project views and machine data retain full history, including Unicode.
python3 - "$here/bin/tmux-agents" "$tmp" <<'VIEWS'
import json, subprocess, sys
from pathlib import Path
cli, tmp = sys.argv[1], Path(sys.argv[2])
root=tmp/'state/tmux-agents/missions'
for scope in ('--projects','--running'):
 data=json.loads(subprocess.check_output([cli,'board','--json',scope]))
 solo=next(p for p in data['projects'] if p['project']=='other')
 assert not solo['missions'] and solo['agents'][0]['name']=='codex-other-outside',solo
other=root/'other'; other.mkdir()
(other/'M1.mission').write_text('id=M1\ntitle=Other <task> 汉字\nowner=codex-other-outside\nstatus=active\ncreated=1\nupdated=2\n')
(root/'project/M3.log').write_text('1\tauthor\tprogress\tFirst history\n2\tauthor\tdecision\tLatest 汉字\n')
def board(*args): return subprocess.check_output([cli,'board',*args],text=True)
local=board()
assert 'M3  Mission=title' in local and 'M10  Later' not in local and 'Other <task>' not in local,local
assert 'M10  Later' in board('--current-all')
assert 'Other <task>' in board('--projects')
# Project boundaries have exactly one blank line and a fitted rule, never edges.
for args in [('--projects',), ('--running',), ('--projects','--all'), ('--running','--all')]:
 text=board(*args)
 assert text.count('─'*140)==1, (args,text)
 assert '\n\n'+'─'*140+'\nMission board' in text, (args,text)
 assert not text.startswith('─') and not text.rstrip().endswith('─'),text
assert '─' not in board() and '─' not in board('--all')
import os,re
for width in (2,15,45):
 text=subprocess.check_output(os.environ['TEST_BOARD_RENDER'].split('\t'),
  env=dict(os.environ,BOARD_MISSION_DIR=str(root/'project'),BOARD_VIEW='projects',BOARD_COLUMNS=str(width),BOARD_COLOR='1'),text=True)
 assert text.count('\x1b[2m'+'─'*width+'\x1b[0m')==1,(width,text)
 assert all(len(line)<=width for line in re.sub(r'\x1b\[[0-9;]*m','',text).splitlines()),(width,text)
running=board('--running')
assert 'Other <task>' in running and 'M10  Later' not in running, running
assert 'outside  codex' in running, running
# Completed-only and empty projects disappear from running, but stay in projects.
empty=root/'empty';empty.mkdir()
complete=root/'complete';complete.mkdir()
(complete/'M1.mission').write_text('id=M1\ntitle=Finished\nowner=absent\nstatus=done\ncreated=1\nupdated=2\n')
assert 'Mission board · empty' not in board('--running')
assert 'Mission board · complete' not in board('--running')
assert 'Mission board · empty' in board('--projects')
assert 'Mission board · complete' in board('--projects')
assert {p['project'] for p in json.loads(board('--json','--running'))['projects']}=={'project','other'}
# A project with no unfinished mission still appears when it has a live agent.
other_mission=(other/'M1.mission').read_text()
(other/'M1.mission').write_text(other_mission.replace('status=active','status=done'))
assert 'Mission board · other' in board('--running')
other_running=next(p for p in json.loads(board('--json','--running'))['projects'] if p['project']=='other')
assert not other_running['missions'] and other_running['agents'],other_running
(other/'M1.mission').write_text(other_mission)
(complete/'M1.mission').unlink();complete.rmdir();empty.rmdir()
assert board('--json','--projects')==board('--json','--projects'), 'JSON key order changed between snapshots'

short=board('--log','1')
assert 'Latest 汉字' in short and 'First history' not in short, short
import re
assert re.search(r'  [0-9]+[smhd] ago · decision · Latest 汉字',short),short
assert 'author' not in short,short
full=board('--log','100')
assert 'First history' in full and 'Latest 汉字' in full, full
snapshot=json.loads(board('--json','--projects'))
assert [p['project'] for p in snapshot['projects']]==['other','project'], snapshot
assert snapshot['projects'][0]['missions'][0]['title']=='Other <task> 汉字', snapshot
mission=next(m for m in snapshot['projects'][1]['missions'] if m['id']=='M3')
assert mission['log']==['1\tauthor\tprogress\tFirst history','2\tauthor\tdecision\tLatest 汉字'], mission
assert snapshot['projects'][0]['agents'][0]['name']=='codex-other-outside', snapshot
# Mission owners and descendants remain present even when their own project differs.
fixture=tmp/'panes'; saved=fixture.read_text()
rows=[r.split('\t') for r in saved.splitlines()]
for r in rows:
 if r[1]=='%0': r[7]='agents-other'
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
def names(nodes):
 return [name for n in nodes for name in [n['name'],*names(n['children'])]]
assert 'claude-project-owner' in names(json.loads(board('--json'))['projects'][0]['agents'])
fixture.write_text(saved)
# A done owner cannot pull a foreign tree into this project's JSON/web agents.
other_record=(other/'M1.mission').read_text()
(other/'M1.mission').write_text(other_record.replace('codex-other-outside','claude-project-owner'))
assert 'claude-project-owner' in names(json.loads(board('--json','--projects'))['projects'][0]['agents'])
(other/'M1.mission').write_text(other_record.replace('codex-other-outside','claude-project-owner').replace('status=active','status=done'))
projects=json.loads(board('--json','--projects'))['projects']
assert 'claude-project-owner' not in names(projects[0]['agents']),projects
assert 'codex-other-outside' in names(projects[0]['agents']),projects
assert 'claude-project-owner' in names(projects[1]['agents']),projects
(other/'M1.mission').write_text(other_record)

# Running hides inactive siblings, but retains ancestors of active descendants.
active_names=names(json.loads(board('--json','--running'))['projects'][1]['agents'])
for suffix in ('owner','child','grand','working','permission','message','needs','main'):
 assert any(n.endswith('-'+suffix) for n in active_names),(suffix,active_names)
for suffix in ('idle','free','untracked','interface','worker','linked'):
 assert not any(n.endswith('-'+suffix) for n in active_names),(suffix,active_names)
assert 'M4  Offline' not in board('--running')
# Only one working owner remains, then its entire project disappears on idle,
# done or unknown, including an idle pinned main and unfinished missions.
rows=[r.split('\t') for r in saved.splitlines()]
for r in rows:
 r[4]=r[12]='-'; r[5]='idle'
 if r[1]=='%9': r[29]='main'
 if r[1]=='%0': r[5]='working'; r[6]='-'
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
single=json.loads(board('--json','--running'))['projects']
assert '─' not in board('--running')
assert len(single)==1 and [m['id'] for m in single[0]['missions']]==['M3'],single
assert names(single[0]['agents'])==['claude-project-owner'],single
text=board('--running')
assert 'owner  claude' in text and 'child  codex' not in text and 'main  claude' not in text,text
for state in ('idle','done','unknown','-'):
 for r in rows: r[5]=state if r[1]=='%0' else 'idle'
 fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
 assert json.loads(board('--json','--running'))['projects']==[],state
 assert board('--running')=='Nothing running right now\n',state
 assert 'M3  Mission=title' in board('--current-all') and 'M4  Offline' in board('--projects'),state
fixture.write_text(saved)
assert all(m['status']!='done' for p in json.loads(board('--json','--running'))['projects'] for m in p['missions'])
for args in [('--log',),('--log','-1'),('--log','abc')]:
 assert subprocess.run([cli,'board',*args],capture_output=True).returncode==2
# A terminal user switches projects, selects missions, and folds full history.
import os, pty, select, time
master, slave=pty.openpty()
process=subprocess.Popen([cli,'board','--watch','30'],stdin=slave,stdout=slave,stderr=subprocess.PIPE)
os.close(slave)
def frame(key=None):
 if key: os.write(master,key)
 data=b''; deadline=time.monotonic()+6
 while b'\x1b[J' not in data and time.monotonic()<deadline:
  if select.select([master],[],[],.1)[0]: data+=os.read(master,65536)
 assert b'\x1b[J' in data, data
 return data.decode()
try:
 initial=frame(); assert '> ▸ M3  Mission=title' in initial, initial
 assert 'M10  Later' not in initial and 'Other <task>' not in initial,initial
 assert 'M10  Later' in frame(b'c')
 assert 'M10  Later' not in frame(b'p')
 assert 'M10  Later' in frame(b'p')
 # Convert an idle leaf to done, then toggle the actual rendered tree twice.
 toggle_saved=fixture.read_text()
 toggle_rows=[r.split('\t') for r in toggle_saved.splitlines()]
 for r in toggle_rows:
  if r[1]=='%16': r[5]='done'
 fixture.write_text('\n'.join('\t'.join(r) for r in toggle_rows)+'\n')
 shown=frame(b'd'); assert 'idle  codex · default  done' in shown,shown
 hidden=frame(b'd'); assert 'idle  codex · default  done' not in hidden and '✓ 1 done' in hidden,hidden
 shown=frame(b'd'); assert 'idle  codex · default  done' in shown and '✓ 1 done' not in shown,shown
 fixture.write_text(toggle_saved);frame(b'd')
 expanded=frame(b' '); assert '> ▾ M3  Mission=title' in expanded and 'First history' in expanded and 'Latest 汉字' in expanded, expanded
 assert re.search(r'[0-9]+[smhd] ago · progress · First history',expanded),expanded
 folded=frame(b'\r'); assert '> ▸ M3  Mission=title' in folded and 'First history' not in folded, folded
 down=frame(b'j'); assert '> M10  Later' in down, down
 empty=frame(b'\r'); assert 'no history yet' in empty and '> M10  Later' in empty,empty
 empty_folded=frame(b'\r'); assert 'no history yet' not in empty_folded,empty_folded
 up=frame(b'\x1b[A'); assert '> ▸ M3  Mission=title' in up, up
 down=frame(b'\x1b[B'); assert '> M10  Later' in down, down
 up=frame(b'k'); assert '> ▸ M3  Mission=title' in up, up
 # Expanded long history retains every CJK/combining character and hangs under text.
 import fcntl, struct, termios, unicodedata
 long_text='汉字 e\u0301 and wrapped history ' * 8
 log=root/'project/M3.log'; old_log=log.read_text()
 log.write_text(f'{int(time.time())}\tauthor\tprogress\t{long_text}\n')
 narrow=[r.split('\t') for r in saved.splitlines()]
 for r in narrow: r[28]='44'
 fixture.write_text('\n'.join('\t'.join(r) for r in narrow)+'\n')
 fcntl.ioctl(master,termios.TIOCSWINSZ,struct.pack('HHHH',8,44,0,0))
 wrapped=frame(b' ')
 plain=re.sub(r'\x1b\[[0-9;?]*[a-zA-Z]','',wrapped).replace('\r','').splitlines()
 def width(text):
  return sum(0 if unicodedata.combining(c) else 2 if unicodedata.east_asian_width(c) in ('W','F') else 1 for c in text)
 assert all(width(line)<=44 for line in plain),plain
 start=next(i for i,line in enumerate(plain) if re.match(r'  [0-9]+[smhd] ago · progress · ',line))
 prefix=re.match(r'  [0-9]+[smhd] ago · progress · ',plain[start])[0]
 pieces=[plain[start][len(prefix):]]
 for line in plain[start+1:]:
  if not line.startswith(' '*len(prefix)): break
  pieces.append(line[len(prefix):])
 assert ''.join(pieces)==long_text,(pieces,long_text)
 footer=plain[plain.index(next(line for line in plain if line.startswith('a all missions'))):]
 assert ''.join(footer)=='a all missions · d done agents · p active here · c full here · r active everywhere · A projects · ↑↓/jk select · Enter/Space history · q quit',footer
 folded=frame(b' '); assert 'wrapped history' not in folded,folded
 log.write_text(old_log); fixture.write_text(saved)
 fcntl.ioctl(master,termios.TIOCSWINSZ,struct.pack('HHHH',40,140,0,0))
 running=frame(b'r'); assert 'Other <task>' in running and 'M10  Later' not in running, running
 assert running.count('─'*140)==1,running
 projects=frame(b'A'); assert 'Other <task>' in projects and 'M10  Later' in projects, projects
 assert projects.count('─'*140)==1,projects
 expanded=frame(b'a'); assert expanded.count('─'*140)==1,expanded
 frame(b'a')
 fcntl.ioctl(master,termios.TIOCSWINSZ,struct.pack('HHHH',40,24,0,0))
 narrow=frame(b'r'); assert narrow.count('─'*24)==1 and '─'*25 not in narrow,narrow
 fcntl.ioctl(master,termios.TIOCSWINSZ,struct.pack('HHHH',40,140,0,0))
 current=frame(b'p'); assert 'Other <task>' not in current and '> ▸ M3  Mission=title' in current, current
 assert '\x1b[1m' not in current and '─' not in current, current
 frame(b'c')
 # Folding earlier completions clamps the picker; the next key moves from that row.
 for n in range(20,25):
  (root/f'project/M{n}.mission').write_text(f'id=M{n}\ntitle=Extra {n}\nowner=absent\nstatus=done\ncreated={n}\nupdated={n}\n')
 frame(b'a')
 for _ in range(6): frame(b'j')
 clamped=frame(b'a'); assert '> ▸ M3  Mission=title' in clamped, clamped
 moved=frame(b'j'); assert '> M10  Later' in moved, moved
 for n in range(20,25): (root/f'project/M{n}.mission').unlink()
 os.write(master,b'q'); assert process.wait(timeout=5)==0
finally:
 if process.poll() is None: process.kill(); process.wait()
 os.close(master)
 assert not process.stderr.read()
# An empty running view tells the user there is nothing to follow, including in watch.
(tmp/'empty-panes').write_text('')
empty_env=dict(os.environ,XDG_STATE_HOME=str(tmp/'empty-state'),BOARD_FIXTURE=str(tmp/'empty-panes'))
local_empty='Nothing running in project · c full project · A projects'
assert subprocess.check_output([cli,'board'],env=empty_env,text=True)==local_empty+'\n'
message='Nothing running right now'
assert subprocess.check_output([cli,'board','--running'],env=empty_env,text=True)==message+'\n'
assert json.loads(subprocess.check_output([cli,'board','--running','--json'],env=empty_env,text=True))['projects']==[]
master, slave=pty.openpty()
process=subprocess.Popen([cli,'board','--watch','30'],env=empty_env,stdin=slave,stdout=slave,stderr=subprocess.PIPE)
os.close(slave)
try:
 assert local_empty in frame()
 assert message in frame(b'r')
 os.write(master,b'q');assert process.wait(timeout=5)==0
finally:
 if process.poll() is None: process.kill();process.wait()
 os.close(master)
 assert not process.stderr.read()
(root/'project/M3.log').unlink()
VIEWS
rm "$tmp/state/tmux-agents/missions/project/"*.mission
"$here/bin/tmux-agents" board --current-all > "$tmp/out"
grep -Fq 'No mission records' "$tmp/out"
grep -Fq 'owner  claude · default' "$tmp/out"
# A missing directory behaves like an empty record set; board.md was ignored above.
rm -rf "$tmp/state/tmux-agents/missions/project"
"$here/bin/tmux-agents" board --current-all > "$tmp/out"
grep -Fq 'No mission records' "$tmp/out"
grep -Fq 'free  codex · default' "$tmp/out"
# Home project labels use home, while agent naming uses ~.
python3 - "$tmp/panes" "$tmp/home-panes" <<'PYHOME'
from pathlib import Path
import sys
r=Path(sys.argv[1]).read_text().splitlines()[0].split('\t')
r[2]='claude-~-owner'; r[7]='agents-home'
Path(sys.argv[2]).write_text('\t'.join(r)+'\n')
PYHOME
(cd "$HOME"; BOARD_FIXTURE="$tmp/home-panes" "$here/bin/tmux-agents" board --current-all) > "$tmp/out"
grep -Fq 'owner  claude · default' "$tmp/out"
if grep -Fq 'claude-~-owner' "$tmp/out"; then echo 'FAIL home prefix'; exit 1; fi
# Width follows the current pane on each invocation, including UTF-8 truncation.
python3 - "$tmp/panes" <<'PY'
from pathlib import Path
import sys
p=Path(sys.argv[1]); rows=[r.split('\t') for r in p.read_text().splitlines()]
for r in rows:r[28]='24'
p.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
PY
"$here/bin/tmux-agents" board --current-all > "$tmp/out"
python3 - "$tmp/out" <<'PY'
import sys
assert all(len(s.rstrip('\n'))<=24 for s in open(sys.argv[1]))
PY
for arg in 0 -1 abc; do
 if "$here/bin/tmux-agents" board --watch "$arg" > /dev/null 2>&1; then echo "FAIL accepted interval $arg"; exit 1; fi
done
if "$here/bin/tmux-agents" board --watch </dev/null > /dev/null 2>&1; then echo 'FAIL watch without tty'; exit 1; fi
out=$("$here/bin/tmux-agents" board --help)
[[ $out == *usage:* ]]
[[ $out == *'Show the three most recently completed missions'* ]]
[[ $out == *'q or Ctrl-C quits.' ]]
# A short-reading consumer must not cause a help write error under pipefail.
"$here/bin/tmux-agents" board --help 2> "$tmp/help-error" | head -1 > "$tmp/help-first"
[ ! -s "$tmp/help-error" ]
[[ $(cat "$tmp/help-first") == usage:* ]]
# Exercise watch on a pseudo-terminal; wait for the actual frame before quitting.
python3 - "$here/bin/tmux-agents" <<'WATCH'
import errno, os, pty, select, subprocess, sys, time
from pathlib import Path
# Visible panes force project resolution; all share one path.
fixture=Path(os.environ['BOARD_FIXTURE'])
rows=[r.split('\t') for r in fixture.read_text().splitlines()]
for r in rows:
    r[7]='work'; r[28]='140'
    if r[9]: r[9]=os.getcwd()
fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
full=subprocess.check_output([sys.argv[1], 'board'], text=True).splitlines()
assert not any('more rows' in line or 'empty-path' in line for line in full), full
# An unresolved project prints one line, including on each watch refresh.
expected = f"board: cannot resolve a project for {os.getcwd()}"
no_project_env = dict(os.environ, BOARD_NO_PROJECT='1')
result = subprocess.run([sys.argv[1], 'board'], env=no_project_env, text=True, capture_output=True)
assert (result.returncode, result.stdout, result.stderr) == (0, expected+'\n', ''), result
# The renderer also handles an absent mission-directory environment value.
renderer_env = dict(os.environ)
renderer_env.pop('BOARD_MISSION_DIR', None)
result = subprocess.run(os.environ['TEST_BOARD_RENDER'].split('\t'), env=renderer_env, text=True, capture_output=True)
assert (result.returncode, result.stdout, result.stderr) == (0, expected+'\n', ''), result
for key, height in ((b'q', 8), (b'q', len(full)+1), (b'\x03', 40), (b'q', 0)):
    no_project = height == 0
    for r in rows: r[29]=str(height)
    fixture.write_text('\n'.join('\t'.join(r) for r in rows)+'\n')
    Path(os.environ['BOARD_CALLS']).write_text('')
    Path(os.environ['BOARD_GIT_CALLS']).write_text('')
    if key == b'q' and not no_project: Path(os.environ['BOARD_FAIL_ONCE']).touch()
    master, slave = pty.openpty()
    process = subprocess.Popen([sys.argv[1], 'board', '--watch', '1'], stdin=slave, stdout=slave, stderr=subprocess.PIPE, env=no_project_env if no_project else None, start_new_session=True)
    os.close(slave)
    os.set_blocking(master, False)
    data = b''
    deadline = time.monotonic() + 10
    try:
        frames = 3 if key == b'q' else 1
        while data.count(b'\x1b[J') < frames and time.monotonic() < deadline:
            if select.select([master], [], [], 1)[0]:
                data += os.read(master, 65536)
        assert data.count(b'\x1b[J') >= frames, data
        if key == b'q' and not no_project:
            assert b'board: refresh failed (retrying)' in data, data
            assert b'Mission board' in data, data
        frame=data.split(b'\x1b[H\x1b[2J\x1b[3J')[-1].split(b'\x1b[J')[0]
        lines=[line.replace(b'\x1b[K', b'').rstrip(b'\r').decode() for line in frame.split(b'\n') if line]
        if no_project:
            rendered = data.split(b'\x1b[H\x1b[2J\x1b[3J')[1:]
            assert len(rendered) >= frames, data
            for refresh in rendered:
                assert refresh.split(b'\x1b[J')[0] == expected.encode()+b'\x1b[K\r\n'+'a all missions · d done agents · p active here · c full here · r active everywhere · A projects · ↑↓/jk select · Enter/Space history · q quit'.encode()+b'\x1b[K\r\n', refresh
            assert process.poll() is None, data
        else:
            assert not any('more rows' in line for line in lines), lines
            assert lines == full + ['a all missions · d done agents · p active here · c full here · r active everywhere · A projects · ↑↓/jk select · Enter/Space history · q quit'], (height, lines, full)
        calls=Path(os.environ['BOARD_CALLS']).read_text().splitlines()
        assert sum(c.startswith('show-option ') for c in calls)==2, calls
        if not no_project:
            assert sum(c.startswith('list-panes ') for c in calls)>=frames, calls
        assert all(c.startswith(('show-option', 'list-panes ')) for c in calls), calls
        git_calls=Path(os.environ['BOARD_GIT_CALLS']).read_text().splitlines()
        assert len(git_calls)==(2 if no_project else 4), git_calls
        if key == b'\x03':
            # No controlling terminal in this harness: deliver the equivalent signal.
            import signal
            process.send_signal(signal.SIGINT)
        else:
            os.write(master, key)
        deadline = time.monotonic() + 5
        while b'\x1b[?25h' not in data and time.monotonic() < deadline:
            if select.select([master], [], [], 1)[0]:
                try:
                    chunk = os.read(master, 65536)
                    if not chunk: break
                    data += chunk
                except OSError as exc:
                    if exc.errno in (errno.EIO, errno.EAGAIN): break
                    raise
        assert b'\x1b[?25h' in data, data
    finally:
        # macOS can keep an exiting PTY child in kernel close until the master closes.
        os.close(master)
        try:
            code = process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            raise
    assert code == (130 if key == b'\x03' else 0), (code, data)
    assert process.stderr.read() == b'', data
    assert b'\x1b[?1049' not in data, data
# A real, private tmux server verifies scrollback rather than only PTY bytes.
import shlex
socket = 'tmux-board-history-' + str(os.getpid())
tmux = [os.environ['BOARD_REAL_TMUX'], '-L', socket]
server_env = dict(os.environ)
server_env.pop('TMUX', None)
server_env.pop('TMUX_PANE', None)
def control(*args):
    return subprocess.check_output(tmux + list(args), env=server_env, text=True)
def wait_for(read, ready):
    deadline = time.monotonic() + 10
    value = read()
    while not ready(value) and time.monotonic() < deadline:
        time.sleep(.02)
        value = read()
    assert ready(value), value
    return value
script = fixture.parent / 'watch-history.sh'
script.write_text('export ' + ' '.join(k+'='+shlex.quote(v) for k,v in os.environ.items()
                  if k.startswith('BOARD_') or k in ('PATH', 'XDG_STATE_HOME')) + '\n' +
                  'cd ' + shlex.quote(os.getcwd()) + '\n' +
                  shlex.quote(sys.argv[1]) + ' board --watch 1\n' +
                  "printf 'BOARD-EXIT:%s\\n' \"$?\"\nexec cat\n")
try:
    control('-f', '/dev/null', 'new-session', '-d', '-s', 'board', '-x', '140', '-y', '8', 'exec cat')
    control('has-session')
    socket_path = control('display-message', '-p', '#{socket_path}').strip()
    assert socket_path and not socket_path.endswith('/default'), socket_path
    control('set-option', '-g', 'default-shell', '/bin/sh')
    control('respawn-pane', '-k', '-t', 'board:0.0', '/bin/sh ' + shlex.quote(str(script)))
    capture = lambda: control('capture-pane', '-p', '-t', 'board:0.0', '-S', '-')
    screen = wait_for(capture, lambda s: full[-1] in s)
    assert 'Mission board · project' in screen, screen
    assert int(control('display-message', '-p', '-t', 'board:0.0', '#{history_size}')) > 0, screen
    assert control('display-message', '-p', '-t', 'board:0.0', '#{alternate_on}').strip() == '0'
    # A later frame replaces scrollback instead of accumulating old boards.
    fixture.write_text(fixture.read_text().replace('report-0', 'updated-report-0'))
    screen = wait_for(capture, lambda s: 'updated-report-0' in s and full[-1] in s)
    assert screen.count('Mission board · project') == 1, screen
    control('copy-mode', '-t', 'board:0.0')
    control('send-keys', '-t', 'board:0.0', '-X', 'history-top')
    assert int(control('display-message', '-p', '-t', 'board:0.0', '#{scroll_position}')) > 0
    control('send-keys', '-t', 'board:0.0', '-X', 'cancel')
    control('send-keys', '-t', 'board:0.0', 'q')
    wait_for(capture, lambda s: 'BOARD-EXIT:0' in s)
    assert control('display-message', '-p', '-t', 'board:0.0', '#{cursor_flag}').strip() == '1'
finally:
    subprocess.run(tmux + ['kill-server'], env=server_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
WATCH
printf 'PASS: board grouping, states, models, missing file, width and snapshot budget\n'
