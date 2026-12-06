import contextlib
import importlib.util
import io
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    'step4_native_check', Path(__file__).resolve().parents[1] / 'check-cmux-step4-native.py')
p = importlib.util.module_from_spec(spec)
spec.loader.exec_module(p)


class NativeCheckSafetyTests(unittest.TestCase):
    def test_refuses_without_explicit_move_consent(self):
        with patch.object(p.sys, 'argv', ['check']), contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit) as failure:
                p.main()
        self.assertEqual(failure.exception.code, 2)

    def test_refuses_nonterminal_before_connections_or_files(self):
        with patch.object(p.sys, 'argv', ['check', '--allow-move']), \
                contextlib.redirect_stdout(io.StringIO()), \
                patch.object(p.importlib.util, 'spec_from_file_location') as connection_import:
            with self.assertRaises(p.CheckError):
                p.main()
            connection_import.assert_not_called()

    def test_emitter_only_writes_expected_synthetic_osc(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            p.emit('idle', 'monk-compat/probe-0123456789ab')
        self.assertEqual(output.getvalue(), '\x1b]7501;state=idle:id=monk-compat/probe-0123456789ab\x1b\\')

    def test_no_input_or_authentication_rpc_is_allowed(self):
        self.assertEqual(p.METHODS, {'system.capabilities', 'window.list', 'workspace.list',
                                    'surface.list', 'window.create', 'window.close', 'surface.move'})

    def test_uuid_comparison_is_canonical(self):
        self.assertEqual(p.ident('ABCDEFAB-0000-0000-0000-000000000001'),
                         'abcdefab-0000-0000-0000-000000000001')
