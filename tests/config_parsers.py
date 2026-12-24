"""Byte contracts shared by project launchers, chain profiles and role commands."""
import base64
import io
import os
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
