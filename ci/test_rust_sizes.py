#!/usr/bin/env python3
"""Offline scenarios for the Rust size limits; no cargo needed."""
import io
import json
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

import rust_sizes


def warning(file_name, line, lines, head):
    return json.dumps({
        'reason': 'compiler-message',
        'message': {
            'code': {'code': 'clippy::too_many_lines'},
            'message': f'this function has too many lines ({lines}/50)',
            'spans': [{'is_primary': True, 'file_name': file_name,
                       'line_start': line, 'text': [{'text': head}]}],
        },
    })


def code(n):
    return ''.join(f'let x{i} = {i};\n' for i in range(n))


class Workspace:
    """A temporary rust/ tree with a baseline, run through main()."""

    def __init__(self, test, files, baseline=None):
        self.dir = tempfile.TemporaryDirectory()
        test.addCleanup(self.dir.cleanup)
        self.root = Path(self.dir.name)
        for rel, text in files.items():
            path = self.root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.baseline = self.root / 'size-baseline.txt'
        if baseline is not None:
            self.baseline.write_text(baseline)

    def run(self, mode, messages=(), finished=True):
        messages = list(messages) + (['{"reason":"build-finished","success":true}'] if finished else [])
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            status = rust_sizes.main([mode], list(messages), self.root, self.baseline)
        return status, out.getvalue() + err.getvalue()


class CodeLines(unittest.TestCase):
    def test_skips_blanks_comments_and_inline_test_modules(self):
        text = (
            '//! crate docs\n'
            'fn a() {}\n'
            '\n'
            '    // indented comment\n'
            '/* block\n'
            '   still comment */\n'
            '/// doc\n'
            'fn b() {}\n'
            '#[cfg(test)]\n'
            'mod tests {\n'
            '    fn t() {\n'
            '    }\n'
            '}\n'
            'fn c() {}\n'
        )
        self.assertEqual(rust_sizes.code_lines(text), 3)

    def test_cfg_test_on_an_item_is_still_counted(self):
        self.assertEqual(rust_sizes.code_lines('#[cfg(test)]\nfn helper() {}\n'), 2)

    def test_nested_test_module_ends_at_its_own_indentation(self):
        text = ('mod outer {\n'
                '    #[cfg(test)]\n'
                '    mod tests {\n'
                '        fn t() {}\n'
                '    }\n'
                '    fn kept() {}\n'
                '}\n')
        self.assertEqual(rust_sizes.code_lines(text), 3)


class Check(unittest.TestCase):
    def test_new_file_and_function_violators_fail(self):
        ws = Workspace(self, {'crates/a/src/big.rs': code(301)}, baseline='')
        status, out = ws.run('check', [warning('crates/a/src/lib.rs', 3, 51, 'pub fn long(')])
        self.assertEqual(status, 1)
        self.assertIn('new violator: crates/a/src/big.rs (limit 300) has 301 lines', out)
        self.assertIn('new violator: crates/a/src/lib.rs fn long (limit 50) has 51 lines', out)

    def test_baselined_violators_pass_and_growth_fails(self):
        baseline = ('file\tcrates/a/src/big.rs\t-\t301\n'
                    'fn\tcrates/a/src/lib.rs\tlong\t51\n')
        ws = Workspace(self, {'crates/a/src/big.rs': code(301)}, baseline=baseline)
        status, out = ws.run('check', [warning('crates/a/src/lib.rs', 3, 51, 'fn long(')])
        self.assertEqual(status, 0, out)
        self.assertIn('ok, 2 baselined violators', out)
        status, out = ws.run('check', [warning('crates/a/src/lib.rs', 3, 52, 'fn long(')])
        self.assertEqual(status, 1)
        self.assertIn('grown: crates/a/src/lib.rs fn long (limit 50) has 52 lines, baseline 51', out)

    def test_shrunk_or_fixed_entries_fail_until_update_lowers_them(self):
        baseline = ('file\tcrates/a/src/big.rs\t-\t320\n'
                    'fn\tcrates/a/src/lib.rs\tlong\t60\n')
        ws = Workspace(self, {'crates/a/src/big.rs': code(310)}, baseline=baseline)
        status, out = ws.run('check')
        self.assertEqual(status, 1)
        self.assertIn('shrunk: crates/a/src/big.rs (limit 300) has 310 lines, baseline 320', out)
        self.assertIn('fixed: crates/a/src/lib.rs fn long (limit 50)', out)
        self.assertEqual(ws.run('update')[0], 0)
        self.assertEqual(ws.baseline.read_text().splitlines()[-1], 'file\tcrates/a/src/big.rs\t-\t310')
        self.assertEqual(ws.run('check')[0], 0)

    def test_update_refuses_new_or_grown_entries(self):
        ws = Workspace(self, {'crates/a/src/big.rs': code(301)}, baseline='')
        status, out = ws.run('update')
        self.assertEqual(status, 1)
        self.assertIn('the baseline only shrinks', out)
        self.assertEqual(ws.baseline.read_text(), '')

    def test_test_files_target_and_other_lints_are_ignored(self):
        ws = Workspace(self, {'crates/a/tests/big.rs': code(400),
                        'crates/a/src/tests.rs': code(400),
                        'target/debug/build/out.rs': code(400)}, baseline='')
        other = json.dumps({'reason': 'compiler-message',
                            'message': {'code': {'code': 'unused'}, 'message': '', 'spans': []}})
        self.assertEqual(ws.run('check', [other, 'not json', '{"reason":"build-finished"}'])[0], 0)

    def test_same_name_functions_in_one_file_get_numbered_keys(self):
        ws = Workspace(self, {}, baseline='')
        sizes = rust_sizes.function_sizes([
            warning(str(ws.root / 'crates/a/src/x.rs'), 90, 55, '    fn parse(&self) {'),
            warning('crates/a/src/x.rs', 10, 60, 'fn parse() {'),
        ], ws.root)
        self.assertEqual(sizes, {('fn', 'crates/a/src/x.rs', 'parse'): 60,
                                 ('fn', 'crates/a/src/x.rs', 'parse#2'): 55})

    def test_allow_list_passes_up_to_its_max_only(self):
        allow = 'fn\tcrates/a/src/lib.rs\tlong\t60\ttable of cases\n'
        ws = Workspace(self, {'size-allow.txt': '# notes\n' + allow}, baseline='')
        self.assertEqual(ws.run('check', [warning('crates/a/src/lib.rs', 3, 60, 'fn long(')])[0], 0)
        status, out = ws.run('check', [warning('crates/a/src/lib.rs', 3, 61, 'fn long(')])
        self.assertEqual(status, 1)
        self.assertIn('over allowed: crates/a/src/lib.rs fn long (limit 50) has 61 lines, allowed 60', out)

    def test_allowed_item_leaves_the_baseline_out_of_it(self):
        ws = Workspace(self, {'size-allow.txt': 'file\tcrates/a/src/big.rs\t-\t400\tgenerated table\n',
                              'crates/a/src/big.rs': code(310)},
                       baseline='file\tcrates/a/src/big.rs\t-\t320\n')
        self.assertEqual(ws.run('check')[0], 0)

    def test_malformed_allow_lines_and_inline_allows_fail(self):
        ws = Workspace(self, {'size-allow.txt': 'fn\tcrates/a/src/lib.rs\tlong\t60\n',
                              'crates/a/src/lib.rs': '#[allow(clippy::too_many_lines)]\nfn f() {}\n',
                              'crates/a/src/m.rs': '#![expect(clippy::too_many_lines, reason = "x")]\n'},
                       baseline='')
        status, out = ws.run('check')
        self.assertEqual(status, 1)
        self.assertIn('size-allow.txt:1: want kind<TAB>path<TAB>name<TAB>max<TAB>reason', out)
        self.assertIn('inline allow: crates/a/src/lib.rs:1', out)
        self.assertIn('inline allow: crates/a/src/m.rs:1', out)

    def test_bad_usage_and_missing_clippy_output(self):
        ws = Workspace(self, {}, baseline='fn\tcrates/a/src/lib.rs\tlong\t60\n')
        self.assertEqual(ws.run('nope')[0], 2)
        status, out = ws.run('update', finished=False)
        self.assertEqual(status, 2)
        self.assertIn('no cargo clippy JSON on stdin', out)
        self.assertIn('long', ws.baseline.read_text())


if __name__ == '__main__':
    unittest.main()
