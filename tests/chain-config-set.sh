#!/usr/bin/env bash
# Live role settings validate first and print reusable tmux.conf lines.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
sock="tmux-chain-set-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-chain-set.XXXXXX")"
. "$here/tests/helpers/cleanup.sh"
# Invoked by EXIT trap.
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
. "$here/tests/helpers/environment.sh"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
mkdir -p "$HOME" "$XDG_CONFIG_HOME"
export XDG_STATE_HOME="$tmp/state"
tmux -L "$sock" -f /dev/null new-session -d -s work /bin/cat
tmux -L "$sock" set -g default-shell /bin/sh
tmux -L "$sock" has-session || exit 1
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'unsafe socket'; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
run() { "$here/bin/tmux-agents" chain-config "$@"; }
run set worker codex -- --model custom > "$tmp/out"
[ "$(run worker --args)" = $'worker\tcodex\t--model custom' ]
grep -qx "set -g @tmux_agents_chain_worker 'codex'" "$tmp/out"
grep -qx "set -g @tmux_agents_chain_worker_args '--model custom'" "$tmp/out"
run set secondary claude > "$tmp/out"
[ "$(run interface --args)" = $'interface\tclaude\t-' ]
run set researcher claude -- --model "single'quote" > "$tmp/conf"
tmux source-file "$tmp/conf"
[ "$(run researcher --args)" = $'researcher\tclaude\t--model single\'quote' ]
for role in main designer interface worker reviewer runner researcher; do
  run set "$role" codex > /dev/null
  [ "$(run "$role")" = codex ]
done
before="$(run --args --sources)"
for role in unknown worker; do
  if run set "$role" missing-executable > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
done
if run set worker codex -- $'bad\nargs' > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
if run set worker codex --model bad > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
for arg in 'two words' $'two\twords' $'two\nwords' ''; do
  if run set worker codex -- --model "$arg" > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
  grep -q 'space-separated without quoting' "$tmp/err"
done
[ "$(run --args --sources)" = "$before" ]
echo 'ok live role set, aliases, literal output, cleared args and validation'

# Named catalogs are private user data; all checks use temporary homes and stubs.
mkdir -p "$tmp/agents"
printf '#!/bin/sh\nprintf "stub-ready\\n"\nexec cat\n' > "$tmp/agents/catalog-agent"
chmod +x "$tmp/agents/catalog-agent"
export TMUX_SPAWN_BIN="$tmp/agents"
export TMUX_AGENTS_CODEX_HOMES="catalog-account=$HOME/account"
unset CLAUDECODE TMUX_AGENTS_PINNED
python3 - "$here" "$tmp" <<'PY'
import concurrent.futures
import fcntl
import os
import pathlib
import shutil
import subprocess
import sys

root, tmp = map(pathlib.Path, sys.argv[1:])
cli = [str(root / 'bin/tmux-agents'), 'chain-profile']
store = [str(root / 'rust/target/release/tmux-agents-rs'), 'config', 'profile']
env = dict(os.environ, TMUX='')
roles = ['main', 'designer', 'interface', 'worker', 'reviewer', 'runner', 'researcher']
catalog = pathlib.Path(env['XDG_CONFIG_HOME']) / 'tmux-agents/chain-profiles'

def call(*args, data=None, ok=True, command=cli, environment=env):
    result = subprocess.run(command + list(args), input=data, env=environment, capture_output=True)
    assert (result.returncode == 0) == ok, (args, result.returncode, result.stderr)
    if not ok:
        assert not result.stdout, (args, 'partial output', result.stdout)
    return result.stdout

def rows(args=b'', agent=b'codex'):
    return b''.join(role.encode() + b'\t' + agent + b'\t' + args + b'\n' for role in roles)

assert call('list') == call('default') == call('select', command=store) == b''
assert not catalog.exists(), 'read-only empty catalog created files'
literal = b'--model "quoted" $HOME ${name} $(touch-nope) \'literal\''
original = rows(literal, b'catalog-account')
# Arbitrary order, legacy alias, no terminal newline, and literal shell syntax.
source = b'\n'.join(reversed(original.rstrip(b'\n').replace(b'interface\t', b'secondary\t').split(b'\n')))
assert call('save', 'A', '-', data=source) == b'A\n'
assert call('show', 'A') == original
assert call('select', 'A', command=store) == b'A\n' + original
assert call('save', 'empty', '-', data=rows(b'none')) == b'empty\n'
assert call('show', 'empty') == rows()
assert call('list') == b'A\nempty\n'
(tmp / 'team.tsv').write_bytes(original)
assert call('save', 'from-file', str(tmp / 'team.tsv')) == b'from-file\n'
assert call('show', 'from-file') == original
call('save', 'from-file', str(tmp / 'missing-file'), ok=False)
assert call('show', 'from-file') == original
call('show', 'a', ok=False)
call('save', 'a', '-', data=rows(), ok=False)
for name in ['', '../escape', '-bad', 'bad/name', 'bad name', 'é', 'bad\nname']:
    call('save', name, '-', data=rows(), ok=False)
bad_inputs = [
    b'', original.rstrip(b'\n') + b'\n\n', original.replace(b'main\t', b'unknown\t', 1),
    original.replace(b'main\t', b'secondary\t', 1), b'\n'.join(original.split(b'\n')[:-2]) + b'\n',
    original.replace(b'main\tcatalog-account\t', b'main\t\t', 1),
    original.replace(b'main\tcatalog-account\t', b'main\tcodex\textra\t', 1),
    original.replace(b'researcher\tcatalog-account', b'researcher\tnonexistent-m96-agent'),
]
for byte in [0, 1, 8, 11, 12, 13, 31, 127]:
    bad_inputs.append(original.replace(b'--model', bytes([byte]) + b'--model', 1))
for data in bad_inputs:
    call('save', 'A', '-', data=data, ok=False)
    assert call('show', 'A') == original, 'failed save changed existing definition'
assert call('default', 'set', 'A') == b'A\n'
assert call('default') == b'A\n'
assert call('select', command=store) == b'A\n' + original
call('delete', 'A', ok=False)
call('default', 'set', 'missing', ok=False)
assert call('default') == b'A\n'
# A vanished executable is exportable but cannot become the default or be saved.
call('save', 'vanished', '-', data=rows(agent=b'catalog-agent'))
(tmp / 'agents/catalog-agent').unlink()
assert call('show', 'vanished') == rows(agent=b'catalog-agent')
call('default', 'set', 'vanished', ok=False)
call('save', 'A', '-', data=rows(agent=b'catalog-agent'), ok=False)
assert call('show', 'A') == original
# Bad explicit sockets fail validation without replacing saved bytes.
bad_env = dict(env, TMUX=str(tmp / 'missing-socket') + ',1,0')
call('save', 'A', '-', data=rows(), environment=bad_env, ok=False)
assert call('show', 'A') == original
# CLI writers publish coherent definitions and default selections under contention.
a, b = rows(b'--model A'), rows(b'--model B')
call('save', 'A', '-', data=a)
call('save', 'B', '-', data=b)

def writer():
    for index in range(8):
        call('save', 'A', '-', data=a if index % 2 else b)
        call('default', 'set', 'A' if index % 2 else 'B')

def reader():
    for _ in range(24):
        selected = call('select', command=store)
        name, body = selected.split(b'\n', 1)
        assert name in (b'A', b'B') and body in (a, b), selected
        if name == b'B':
            assert body == b

with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
    futures = [pool.submit(writer), pool.submit(reader), pool.submit(reader)]
    for future in futures:
        future.result()
# Hold validation at an explicit pipe barrier: readers and writers share one lock.
harness = tmp / 'store-harness'
harness.mkdir()
ready, release = tmp / 'validation-ready', tmp / 'validation-release'
os.mkfifo(ready)
os.mkfifo(release)
# Validation runs in process; its first tmux call is the barrier.
real_tmux = shutil.which('tmux')
gate = harness / 'tmux'
gate.write_text('#!/usr/bin/env python3\nimport os, sys\n'
                'held = os.path.join(os.environ["HARNESS"], "held")\n'
                'if not os.path.exists(held):\n'
                '    open(held, "w").close()\n'
                '    with open(os.environ["READY"], "w") as f: f.write("ready")\n'
                '    with open(os.environ["RELEASE"]) as f: f.read()\n'
                'os.execv(os.environ["REAL_TMUX"], ["tmux"] + sys.argv[1:])\n')
gate.chmod(0o755)
barrier_env = dict(env, READY=str(ready), RELEASE=str(release), HARNESS=str(harness),
                   REAL_TMUX=real_tmux, TMUX=os.environ['TMUX'],
                   PATH=str(harness) + os.pathsep + env['PATH'])
held = subprocess.Popen(store + ['save', 'barrier', '-'], stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=barrier_env)
held.stdin.write(a)
held.stdin.close()
with ready.open() as signal:
    assert signal.read() == 'ready'
fd = os.open(catalog, os.O_RDONLY)
try:
    try:
        fcntl.flock(fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
    except BlockingIOError:
        pass
    else:
        raise AssertionError('writer validation occurred outside the catalog lock')
finally:
    os.close(fd)
with release.open('w') as signal:
    signal.write('continue')
assert held.wait(timeout=10) == 0, held.stderr.read()
assert held.stdout.read() == b'barrier\n'
assert call('show', 'barrier') == a
# Broken stored defaults and definitions never return a partial selected name.
(catalog / 'default').write_bytes(b'missing\n')
call('select', command=store, ok=False)
(catalog / 'default').write_bytes(b'A\n')
(catalog / 'A.tsv').write_bytes(a + b'broken\n')
call('select', command=store, ok=False)
call('show', 'A', ok=False)
call('save', 'A', '-', data=a)
call('default', 'clear')
call('default', 'clear')
assert call('select', command=store) == b''
call('delete', 'vanished')
call('delete', 'vanished', ok=False)
print('ok named catalog CRUD, byte validation, literal args, offline validation and concurrent selection')
PY

profile() { "$here/bin/tmux-agents" chain-profile "$@"; }
# Opt a legacy explicit main into a profile; switches never alter role defaults.
tmux set-option -p -t %0 @agent catalog-main
"$here/bin/tmux-agents" role main --from catalog-main > "$tmp/role"
profile use A --from catalog-main > "$tmp/selected"
IFS=$'\t' read -r root_id selected_name revision < "$tmp/selected"
[ "$selected_name" = A ] && [ -n "$root_id" ] && [ -n "$revision" ]
[ "$(run --args --sources)" = "$before" ]
[ -z "$(profile default)" ]
. "$here/tests/helpers/fixtures.sh"
chain_profile_decode "$(record_get "$root_id" chain_active)"
# Role variables are assigned dynamically by chain_profile_decode.
# shellcheck disable=SC2154
[ "$chain_profile_name" = A ] && [ "$chain_main_args" = '--model A' ]
profile use B --from catalog-main > "$tmp/selected"
chain_profile_decode "$(record_get "$root_id" chain_active)"
[ "$chain_profile_name" = B ] && [ "$chain_main_args" = '--model B' ]
profile use A --from catalog-main > "$tmp/selected"
profile delete A
# Runtime retains a frozen selection even after catalog deletion.
. "$here/tests/helpers/fixtures.sh"
active_before="$(record_get "$root_id" chain_active)"
[ -n "$active_before" ]
if profile use missing --from catalog-main > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
[ ! -s "$tmp/out" ]
[ "$(record_get "$root_id" chain_active)" = "$active_before" ]
# A valid switch repairs corrupt active data and reapplying creates a new revision.
record_set "$root_id" chain_active malformed
profile use B --from catalog-main > "$tmp/selected"
IFS=$'\t' read -r root_id selected_name revision < "$tmp/selected"
profile use B --from catalog-main > "$tmp/selected"
IFS=$'\t' read -r root_again selected_name revision_again < "$tmp/selected"
[ "$root_again" = "$root_id" ] && [ "$revision_again" != "$revision" ]
active_before="$(record_get "$root_id" chain_active)"
# A helper, role-less pane, dead pane, shell, or trusted foreign caller cannot switch.
tmux new-window -d -n helper /bin/cat
tmux set-option -p -t %1 @agent catalog-helper
tmux set-option -p -t %1 @parent %0
tmux set-option -p -t %1 @role main
for target in catalog-helper no-such-main; do
  if profile use B --from "$target" > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
  [ ! -s "$tmp/out" ]
done
tmux set -p -t %1 @agent_id a000000000002
if TMUX_AGENTS_ID=a000000000002 TMUX_PANE=%1 profile use B --from catalog-main > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
tmux set-option -pu -t %0 @role
if profile use B --from catalog-main > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
tmux set-option -p -t %0 @role main
tmux set-option -p -t %0 @shell 1
if profile use B --from catalog-main > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
tmux set-option -pu -t %0 @shell
tmux set-option -pu -t %1 @parent
tmux set-option -w -t %1 remain-on-exit on
tmux respawn-pane -k -t %1 /usr/bin/true
for ((attempt=0; attempt<100; attempt++)); do
  [ "$(tmux display-message -p -t %1 '#{pane_dead}')" != 1 ] || break
done
[ "$(tmux display-message -p -t %1 '#{pane_dead}')" = 1 ]
if profile use B --from catalog-helper > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
[ "$(record_get "$root_id" chain_active)" = "$active_before" ]
echo 'ok root switch, fresh revisions, malformed snapshot repair and caller authorization'

# A root can exit after use checks identity but before its publisher commits.
# Hold only publication's live root recheck, leaving the real locked write
# intact, through a tmux stub that either implementation reaches.
mkdir "$tmp/use-race"
export CATALOG_BARRIER_READY="$tmp/use-ready" CATALOG_BARRIER_RELEASE="$tmp/use-release"
cat > "$tmp/use-race/tmux" <<RUNTIME
#!/bin/bash
case "\$*" in
  *'#{pane_id}	#{@agent_id}	#{@agent}	#{@role}	#{@parent}	#{pane_dead}	#{@shell}'*)
    printf 'ready\n' > "\$CATALOG_BARRIER_READY"
    IFS= read -r _release < "\$CATALOG_BARRIER_RELEASE" || exit 1 ;;
esac
exec $(command -v tmux) "\$@"
RUNTIME
chmod +x "$tmp/use-race/tmux"
CATALOG_PROFILE="$here/bin/tmux-agents-chain-profile" python3 - "$tmp" "$root_id" "$(sessions_dir)" <<'PYRACE'
import os
import pathlib
import selectors
import subprocess
import sys

tmp, root_id, records = sys.argv[1:]
tmp = pathlib.Path(tmp)
record = pathlib.Path(records) / root_id

def active():
    # Closing the root may legitimately update other bookkeeping fields.
    return next(line for line in record.read_bytes().splitlines() if line.startswith(b'chain_active='))

before = active()
ready = pathlib.Path(os.environ['CATALOG_BARRIER_READY'])
release = pathlib.Path(os.environ['CATALOG_BARRIER_RELEASE'])
os.mkfifo(ready)
os.mkfifo(release)
ready_fd = os.open(ready, os.O_RDONLY | os.O_NONBLOCK)
release_fd = os.open(release, os.O_RDWR | os.O_NONBLOCK)
process = subprocess.Popen([os.environ['CATALOG_PROFILE'], 'use', 'B', '--from', 'catalog-main'],
                           env=dict(os.environ, PATH=str(tmp / 'use-race') + ':' + os.environ['PATH']),
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE)
try:
    with selectors.DefaultSelector() as events:
        events.register(ready_fd, selectors.EVENT_READ)
        assert events.select(timeout=15), 'use never reached the publication barrier'
        assert os.read(ready_fd, 64) == b'ready\n', 'unexpected publication barrier signal'
    subprocess.run(['tmux', 'kill-pane', '-t', '%0'], check=True)
    live_ids = subprocess.check_output(['tmux', 'list-panes', '-a', '-F', '#{@agent_id}'])
    assert root_id.encode() not in live_ids.splitlines(), 'root identity is still live'
    os.write(release_fd, b'continue\n')
    stdout, stderr = process.communicate(timeout=15)
    assert process.returncode != 0, ('use reported success after root exit', stdout, stderr)
    assert stdout == b'', ('use printed success after root exit', stdout)
    assert active() == before, 'failed switch changed the historical root selection'
finally:
    if process.poll() is None:
        process.kill()
        process.communicate(timeout=5)
    os.close(ready_fd)
    os.close(release_fd)
print('ok root exit at publication rejects use without success output or historical selection changes')
PYRACE
