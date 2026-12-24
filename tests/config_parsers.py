"""Byte contracts shared by project launchers, chain profiles and role commands."""
import base64
import io
import os
import subprocess
import tempfile
import unittest
from contextlib import redirect_stderr
from pathlib import Path
from unittest.mock import patch

import tmux_agents_config as config


class ConfigParsers(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name).resolve()
        env = patch.dict(os.environ, HOME=str(self.home))
        env.start()
        self.addCleanup(env.stop)

    def cli(self, command: str, *args: str) -> subprocess.CompletedProcess[bytes]:
        executable = Path(config.__file__).with_name('tmux-agents-' + command)
        env = dict(PATH=os.environ['PATH'], HOME=str(self.home), TMPDIR=str(self.home), LANG='en_US.UTF-8',
                   PYTHONIOENCODING='utf-8:strict')
        return subprocess.run([executable, *args], cwd=self.home, env=env, capture_output=True)

    def test_raw_project_bytes(self) -> None:
        data = b'x name=caf\xff unknown\xfe\n'
        (self.home / 'p').write_bytes(data)
        result = self.cli('project-config', 'records', 'p', 'q')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, os.fsencode(self.home / 'x') + b'\0caf\xff\x000\0\0\0' + b'1\0')
        self.assertEqual(result.stderr, b"p:1: unknown field 'unknown\xfe'; ignored\n")
        self.assertEqual(self.cli('project-config', 'list', 'p', 'q').stdout, data)
        edit = self.cli('project-config', 'set', 'p', 'q', os.fsdecode(b'caf\xff'), 'resume=id')
        self.assertEqual(edit.returncode, 0, edit.stderr)
        self.assertEqual(edit.stdout, b"x 'name=caf\xff' 'unknown\xfe' resume=id\n")
        self.assertEqual((self.home / 'q').read_bytes(), edit.stdout)

    def test_raw_chain_caller(self) -> None:
        result = self.cli('chain-config', 'main', '--from', os.fsdecode(b'x\xff'))
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stderr, b'tmux-agents-chain-config: --from requires a live tmux server\n')

    def test_case_sensitive_session_options(self) -> None:
        for flag in (b'-R', b'--RESUME', b'--SESSION-ID'):
            args = b'claude ' + flag + b' AAAA1111-0000-2222-3333-ABCDEF123456'
            self.assertEqual(config.process_fields(args), ('', ''))

    def test_ambiguous_final_line(self) -> None:
        (self.home / 'p').write_bytes(b'x name=a\ny name=a')
        for action, field in [('set', 'resume=id'), ('unset', 'resume')]:
            result = self.cli('project-config', action, 'p', 'q', 'a', field)
            self.assertEqual(result.returncode, 1)
            self.assertEqual(result.stderr, b"ambiguous project 'a'; choose a unique name:\n"
                             b'  line 1: x name=a\n  line 2: y name=a\n')

    def test_save_without_directory(self) -> None:
        result = self.cli('project-config', 'save', 'p', 'q')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.home / 'q').read_bytes(), b'~\n')

    def test_records(self) -> None:
        rows = config.parse_projects([
            '# projects\n', r'''"~/two words" 'name=one # two' role=main resume=abc # keep''',
            r'''~ 'command=printf "a b"' resume=ignored''', '/ shell',
        ], 'projects')
        self.assertEqual(rows[0].comment, '# keep')
        expected = [[str(self.home / 'two words'), 'one # two', '0', 'abc', '', '1'],
                    [str(self.home), self.home.name, '1', 'ignored', 'printf "a b"', '0'],
                    ['/', 'root', '1', '', '', '0']]
        self.assertEqual(''.join(r.record() for r in rows),
                         ''.join('\0'.join(fields) + '\0' for fields in expected))

    def test_literal_words(self) -> None:
        fields = ["it's", 'name=two words', 'command=$(touch nope) #', 'a\\b', '']
        self.assertEqual(config.words(config.render(fields), 'p'), (fields, ''))
        self.assertEqual(config.words(r'''a\ b "c\q" name=\#x#comment''', 'p'),
                         (['a b', 'cq', 'name=#x'], '#comment'))

    def test_native_resume(self) -> None:
        for command in ('claude --resume x-y', 'codex resume x-y'):
            row = config.parse_projects([f'~ shell command="{command}"'], 'p')[0]
            self.assertEqual(row.tokens, ['~', 'role=main', 'resume=x-y'])
            row = config.parse_projects([f'~ command="{command}" resume=explicit'], 'p')[0]
            self.assertEqual((row.command, row.shell, row.resume), ('', 0, 'explicit'))
        row = config.parse_projects(['~ command="codex resume x --flag"'], 'p')[0]
        self.assertEqual((row.command, row.shell), ('codex resume x --flag', 1))

    def test_invalid_lines(self) -> None:
        err = io.StringIO()
        with redirect_stderr(err), self.assertRaises(SystemExit) as failure:
            config.parse_projects(['~ role=worker name=', '~ "name=bad'], 'p')
        self.assertEqual(failure.exception.code, 255)
        self.assertEqual(err.getvalue(), "p:1: unknown field 'role=worker'; ignored\n"
                         "p:1: unknown field 'name='; ignored\np:2: malformed quoting; config unchanged\n")

    def test_missing_directory_with_trailing_slash(self) -> None:
        row = config.parse_projects(['~/missing/'], 'p')[0]
        self.assertEqual(row.directory, str(self.home) + '/missing/')
        self.assertEqual(row.name, 'missing')

    def test_process_fields(self) -> None:
        sid = 'AAAA1111-0000-2222-3333-ABCDEF123456'
        model, actual = config.process_fields(f'claude -m=sonnet --resume {sid}'.encode())
        self.assertEqual(base64.b64decode(model), b'--model\0sonnet\0')
        self.assertEqual(actual, sid.lower())
        self.assertEqual(config.process_fields(b'claude --resume label --model "two words"'), ('', ''))

    def test_profile(self) -> None:
        data = b''.join(role.encode() + b'\tcodex\t\xff\n' for role in config.ROLES)
        self.assertEqual(config.profile_rows(data.replace(b'interface', b'secondary')), data)
        with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            config.profile_rows(data + b'secondary\tcodex\tnone\n')

    def test_chain_arguments(self) -> None:
        self.assertEqual(config.parse_chain('role', ['secondary', '--from', 'my pane']),
                         ['claim', 'interface', 'my pane'])
        self.assertEqual(config.parse_chain('chain-config', ['set', 'worker', 'codex', '--', '--model', 'x']),
                         ['set', 'worker', 'codex', '--model x'])
        for args in (['set', 'main', 'codex', '--', 'a b'], ['--from'], ['--args', '--args'], ['unknown']):
            with self.assertRaises(ValueError):
                config.parse_chain('chain-config', args)


if __name__ == '__main__':
    unittest.main()
