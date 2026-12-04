#!/usr/bin/env bash
# Static skill discovery checks; no network, tmux server or YAML dependency.
# Uses the repository's single-line name/description frontmatter convention.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
shopt -s nullglob
files=("$here"/skills/*/SKILL.md)
for skill in tmux-agents tmux-agents-setup tmux-agents-perf agent-chain tmux-agents-roles tmux-agents-contribute; do
  if [ ! -f "$here/skills/$skill/SKILL.md" ]; then
    echo "FAIL  missing required skill: $skill"
    exit 1
  fi
done

for file in "${files[@]}"; do
  if [ ! -s "$file" ]; then
    echo "FAIL  $file: empty skill file"
    exit 1
  fi
done

awk '
function fail(message) {
  print "FAIL  " file ": " message
  failures++
}
function scalar(value, quote) {
  sub(/^[[:space:]]+/, "", value)
  sub(/[[:space:]]+$/, "", value)
  quote = substr(value, 1, 1)
  if ((quote == "\"" || quote == sprintf("%c", 39)) &&
      substr(value, length(value), 1) == quote)
    value = substr(value, 2, length(value) - 2)
  sub(/^[[:space:]]+/, "", value)
  sub(/[[:space:]]+$/, "", value)
  return value
}
function finish(    parts, n, folder) {
  if (file == "") return
  if (!started || !closed) fail("missing or unclosed frontmatter")
  if (name == "") fail("name must be non-empty")
  if (description == "") fail("description must be non-empty")
  n = split(file, parts, "/")
  folder = parts[n - 1]
  if (name != "" && name != folder) fail("name must match folder " folder)
  if (name != "" && seen[name]++) fail("duplicate skill name " name)
  if (failures == before) print "ok    " folder
}
FNR == 1 {
  finish()
  file = FILENAME
  started = ($0 == "---")
  closed = 0
  name = description = ""
  before = failures
  next
}
started && !closed && $0 == "---" { closed = 1; next }
started && !closed && /^(name|description):/ {
  key = $0
  sub(/:.*/, "", key)
  value = $0
  sub(/^[^:]*:/, "", value)
  value = scalar(value)
  if (key == "name") name = value
  else description = value
}
END {
  finish()
  exit (failures != 0)
}
' "${files[@]}"

# Shell creation is agent-authorized only with explicit ownership.
python3 - "$here" <<'PYRULES'
import json
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
allow = json.loads((root / "integrations/claude/settings.json").read_text())["permissions"]["allow"]
assert "Bash(tmux-shell --from:*)" in allow, "missing owned-shell Claude permission"
assert "Bash(tmux-shell:*)" not in allow, "unrestricted Claude shell permission"
rules = (root / "integrations/codex/tmux-agents.rules").read_text().splitlines()
assert 'prefix_rule(pattern=["tmux-shell", "--from"], decision="allow")' in rules, "missing owned-shell Codex permission"
assert 'prefix_rule(pattern=["tmux-shell"], decision="allow")' not in rules, "unrestricted Codex shell permission"
assert 'prefix_rule(pattern=["tmux-agents", "chain-config"], decision="allow")' in rules, "missing chain-config query permission"
assert 'prefix_rule(pattern=["tmux-agents", "chain-config", "set"], decision="prompt")' in rules, "chain-config writes must prompt"
for verb in ['list', 'show', 'default']:
    assert f'prefix_rule(pattern=["tmux-agents", "chain-profile", "{verb}"], decision="allow")' in rules
assert 'prefix_rule(pattern=["tmux-agents", "chain-profile"], decision="allow")' not in rules
ask = json.loads((root / "integrations/claude/settings.json").read_text())["permissions"]["ask"]
for verb in ['save', 'delete', 'use']:
    assert f'prefix_rule(pattern=["tmux-agents", "chain-profile", "{verb}"], decision="prompt")' in rules
    assert f'Bash(tmux-agents chain-profile {verb}:*)' in ask
for verb in ['set', 'clear']:
    assert f'prefix_rule(pattern=["tmux-agents", "chain-profile", "default", "{verb}"], decision="prompt")' in rules
    assert f'Bash(tmux-agents chain-profile default {verb}:*)' in ask
assert "Bash(tmux-agents chain-profile:*)" not in allow
assert "Bash(tmux-agents chain-profile default:*)" not in allow
assert "Bash(tmux-agents chain-profile default)" in allow
print("ok    shell permissions require --from; profile mutations require approval")
PYRULES
