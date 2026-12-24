"""Line-oriented checks for repository shell scripts and test socket setup."""
from pathlib import Path
import re
import sys

BASH4 = re.compile(
    r"\b(?:declare|local|typeset)\s+-\w*[An]|\b(?:mapfile|readarray|coproc|globstar)\b"
    r"|\$\{[!#]?[\w@*]+(?:\[[^]]+\])?(?:\^|,|@Q\})|&>>|\|&|\[\[\s+!?\s*-v\b|\bwait\s+-n\b")
COMMAND = re.compile(
    r"(?:^|[;|&{(\x60]|\b(?:if|then|else|do|while|until|command|exec|env|time|xargs|timeout\s+\S+)\s+|!\s+)"
    r"\s*(?P<override>TMUX=\S*\s+)?(?:/\S*/)?tmux(?=\s|$|[;)&|])")
LABEL = re.compile(r"""^-L\s*["']?([^"'\s;]+)""")


def violations(path, source):
    suite = path.parent == Path("tests") and path.suffix == ".sh"
    scopes = []
    sockets = set()
    validated = set()
    isolated = False
    for number, raw in enumerate(source.splitlines(), 1):
        line = raw.strip()
        if line.startswith("#"):
            continue
        if BASH4.search(line):
            yield number, "requires Bash newer than 3.2"
        if not suite:
            continue
        # Suites may switch to bare commands after exporting the -L server path.
        assignment = re.match(r'(\w+)="\$\(.*? -L (.*?) display(?:-message)? .*#\{socket_path\}', line)
        if assignment and assignment[2].strip("\"'") != "default":
            sockets.add(assignment[1])
        for name in sockets:
            if line.startswith(f'case "${name}" in ') and "*/default" in line and "''" in line:
                validated.add(name)
        if line == "(":
            scopes.append(isolated)
        if line.startswith(")") and scopes:
            isolated = scopes.pop()
        # Shared setup validates the server and exports its socket.
        if line == '. "$here/tests/helpers/spawn-names.sh"':
            isolated = True
        if line.startswith("export TMUX="):
            value = line.split("=", 1)[1]
            isolated = any(value.startswith((f'"${name},', f'"${name}"')) for name in validated)
        if re.match(r"unset .*\bTMUX\b", line):
            isolated = False
        for call in COMMAND.finditer(line):
            args = line[call.end():].strip()
            # Embedded Python uses tmux as a list variable in board.sh.
            if path.name == "board.sh" and args.startswith(("= [", "+ ")):
                continue
            # Stub scripts run inside the private pane and inherit its TMUX.
            if path.name in ("chain-target.sh", "launcher.sh") and '"$TEST_LOG/$TMUX_PANE.' in line:
                continue
            label = LABEL.match(args)
            if label and label[1] != "default":
                continue
            if call["override"] or not isolated or args.startswith(("-L", "-S")):
                yield number, "use tmux -L with a private test socket"


if __name__ == "__main__":
    errors = [f"{path}:{n}: {message}" for path in map(Path, sys.argv[1:])
              for n, message in violations(path, path.read_text())]
    if errors:
        sys.exit("\n".join(errors))
