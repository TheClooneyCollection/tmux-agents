"""Offline guard regressions. No real tmux commands are executed."""
import os
from pathlib import Path
import tempfile
import unittest

from history import git, linear_history, release_boundary
from shell_guards import violations


class Guards(unittest.TestCase):
    def test_shell(self):
        path = Path("tests/example.sh")
        for line in ("declare -A a", "mapfile a", "readarray a", "echo ${a^^}",
                     "local -A a", "typeset -gn ref", "declare -n ref", "echo ${a^}",
                     "echo ${a,}", "echo ${a@Q}", "a |& b", "[[ -v name ]]",
                     "coproc task", "shopt -s globstar", "wait -n", "{ tmux ls; }",
                     "timeout 5 tmux ls", "time tmux ls", "echo x | xargs tmux ls",
                     "echo ${a,,}", "cmd &>>log", "tmux kill-server",
                     "x=$(tmux display)", "tmux -L default ls", "TMUX= tmux ls"):
            self.assertTrue(list(violations(path, line)), line)
        setup = """. "$here/tests/helpers/environment.sh"
tmux -L test new-session -d
S="$(tmux -L test display -p '#{socket_path}')"
case "$S" in ''|*/default) exit 1 ;; esac
export TMUX="$S,1,0"
tmux ls
"""
        self.assertFalse(list(violations(path, setup)))
        self.assertTrue(list(violations(path, setup + "unset TMUX\ntmux ls")))
        self.assertTrue(list(violations(path, setup.replace("*/default", "foo"))))

    def test_bash32_assertions(self):
        path = Path("tests/example.sh")
        setup = "set -euo pipefail\n"
        for line in ("[[ x == y ]]", "  [[ $a && $b ]]; # check both"):
            self.assertTrue(list(violations(path, setup + line)), line)
        for line in ("[[ $a ]] || exit 1", "if [[ $a ]]; then", "[[ $a ]] && echo ok"):
            self.assertFalse(list(violations(path, setup + line)), line)

    def test_identity_isolation(self):
        path = Path("tests/example.sh")
        helper = '. "$here/tests/helpers/environment.sh"\n'
        for start in ('export TMUX_PANE=%0\n', 'export TMUX=test,1,0\n',
                      'tmux -L test new-session -d\n', '"$real_tmux" -L test new-session -d\n',
                      '. "$here/tests/helpers/spawn-names.sh"\n'):
            self.assertTrue(list(violations(path, 'unset TMUX TMUX_PANE TMUX_AGENTS_PINNED\n' + start)))
            self.assertTrue(list(violations(path, start + helper)))
            self.assertFalse(list(violations(path, helper + start)))

    def test_config_isolation(self):
        path = Path("tests/example.sh")
        server = '. "$here/tests/helpers/environment.sh"\ntmux -L test new-session -d\n'
        home = 'export HOME="$tmp/home"\n'
        config = 'export XDG_CONFIG_HOME="$tmp/config"\n'
        helper = '. "$here/tests/helpers/chain-environment.sh"\n'
        for call in ('"$B/tmux-agents" start chain', 'tmux-agents chain-config main',
                     'tmux-agents-chain-profile list', 'tmux-agents main-sequence list',
                     'settings_get result VAR @option default'):
            for setup in ('export XDG_STATE_HOME="$tmp/state"\n', home, config, server + home + config):
                self.assertTrue(list(violations(path, setup + call)), call)
            for setup in (home + config, helper):
                self.assertFalse(list(violations(path, setup + server + call)), call)

    def test_history(self):
        with tempfile.TemporaryDirectory() as directory:
            previous = Path.cwd()
            try:
                os.chdir(directory)
                git("init", "-q")
                git("config", "user.name", "Test")
                git("config", "user.email", "ci@example.invalid")
                tree = git("write-tree")

                def commit(*parents):
                    args = [arg for parent in parents for arg in ("-p", parent)]
                    return git("commit-tree", tree, "-m", "fixture", *args)

                root = commit()
                head = commit(root)
                merge = commit(root, head)
                release_boundary(False)
                with self.assertRaises(SystemExit):
                    release_boundary(True)
                git("update-ref", "refs/remotes/origin/main", head)
                git("update-ref", "refs/tags/v1.9.0", root)
                release_boundary(True)  # Missing dev skips even in CI.
                dev = "refs/remotes/origin/dev"
                git("update-ref", dev, root)
                with self.assertRaisesRegex(SystemExit, head):
                    release_boundary(True)
                git("update-ref", dev, commit(head))
                release_boundary(True)  # Approved main change is already on dev.
                git("update-ref", dev, root)
                git("update-ref", "refs/tags/v1.10.0", head)
                release_boundary(True)
                git("update-ref", "refs/remotes/origin/main", root)
                release_boundary(True)
                linear_history(root, head)
                linear_history(merge, commit(merge))
                for base in (root, "0" * 40, "f" * 40):
                    with self.assertRaises(SystemExit):
                        linear_history(base, merge)
            finally:
                os.chdir(previous)


if __name__ == "__main__":
    unittest.main()
