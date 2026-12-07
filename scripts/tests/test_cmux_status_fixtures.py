import contextlib
import importlib.util
import io
from pathlib import Path
import unittest
from unittest.mock import patch


SPEC = importlib.util.spec_from_file_location(
    'status_fixtures', Path(__file__).resolve().parents[1] / 'cmux-status-fixtures.py')
fixture = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(fixture)
MARKER = 'monk-compat/probe-012345abcdef'


class Terminal(io.StringIO):
    def isatty(self):
        return True


class StatusFixturesTests(unittest.TestCase):
    def run_fixture(self, output=None, extra=(), sleep=None):
        output = output if output is not None else Terminal()
        error = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(error), \
                patch.dict('os.environ', {'CMUX_SURFACE_ID': 'disposable'}, clear=True), \
                patch.object(fixture.time, 'sleep', side_effect=sleep):
            result = fixture.main(['--marker', MARKER, '--hold-seconds', '0',
                                   '--report-delay', '0', *extra])
        return result, output.getvalue(), error.getvalue()

    def test_only_osc_on_stdout_and_final_clear(self):
        result, output, error = self.run_fixture()
        expected = ''.join('\x1b]7501;' + body + '\x1b\\'
                           for _, reports, _ in fixture.scenarios(MARKER) for body in reports)
        self.assertEqual(result, 0)
        self.assertEqual(output, expected + '\x1b]7501;state=clear\x1b\\')
        self.assertIn('WARNING', error)

    def test_boundaries_and_replacement(self):
        stages = list(fixture.scenarios(MARKER))
        batches = [reports for _, reports, _ in stages
                   if reports[0].startswith('state=working:id=monk-compat/batch/')]
        self.assertEqual([len(reports) for reports in batches], [1, 32, 33, 256])
        self.assertTrue(all(len(set(reports)) == len(reports) for reports in batches))
        bodies = [body for _, reports, _ in stages for body in reports]
        progress = bodies.index('state=working:id=monk-compat/child:progress=42')
        self.assertEqual(bodies[progress + 1], 'state=working:id=monk-compat/child')
        self.assertIn('state=clear:id=monk-compat/parent', bodies)

    def test_interruption_clears(self):
        result, output, _ = self.run_fixture(sleep=KeyboardInterrupt)
        self.assertEqual(result, 130)
        self.assertTrue(output.endswith('\x1b]7501;state=clear\x1b\\'))

    def test_pipe_rejected_without_emission(self):
        output = io.StringIO()
        with self.assertRaises(SystemExit):
            self.run_fixture(output)
        self.assertEqual(output.getvalue(), '')

    def test_missing_cmux_rejected(self):
        output = Terminal()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(io.StringIO()), \
                patch.dict('os.environ', {}, clear=True), self.assertRaises(SystemExit):
            fixture.main(['--marker', MARKER])
        self.assertEqual(output.getvalue(), '')

    def test_invalid_arguments_never_emit(self):
        for extra in [('--marker', 'bad\x1b'), ('--hold-seconds', '-1'),
                      ('--report-delay', 'nan'), ('--hold-seconds', 'inf')]:
            output = Terminal()
            with self.subTest(extra=extra), self.assertRaises(SystemExit):
                self.run_fixture(output, extra)
            self.assertEqual(output.getvalue(), '')


if __name__ == '__main__':
    unittest.main()
