#!/usr/bin/env python3
"""Recorder tests use controlled Python subprocesses, never Cell/Cargo/GUI.

Runtime artifacts are created only when tests are explicitly run, below Codex.
These tests do not establish Host RPC counts, real Agent decisions or performance.
"""
import hashlib
import io
from pathlib import Path
import sys
import tempfile
import unittest

import agent_cli_benchmark as benchmark

ARTIFACTS = Path('/Volumes/App/codex/Cell-editor-cli/agent/a0/benchmark-tests')


class RecorderTests(unittest.TestCase):
    def setUp(self):
        ARTIFACTS.mkdir(parents=True, exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(prefix='recorder-', dir=ARTIFACTS)
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)

    def args(self, invocation='one', phase='cold', kind='cli', extra=(), code=None):
        return benchmark.parser().parse_args([
            'record', '--output-dir', str(self.root / 'archive'), '--task-id', 'task-1',
            '--step-id', 'edit-1', '--invocation-id', invocation,
            '--phase', phase, '--kind', kind, *extra, '--', sys.executable, '-c',
            code or "import sys;data=sys.stdin.buffer.read();sys.stdout.buffer.write(data+b'OUT');sys.stderr.buffer.write(b'ERR')"])

    def test_actual_subprocess_raw_bytes_hashes_and_explicit_associations(self):
        args = self.args(extra=('--input', '-', '--operation-id', 'original-operation', '--decision'))
        result, archive = benchmark.record(args, io.BytesIO(b'\x00stdin\xff'))
        self.assertEqual(result['returncode'], 0)
        self.assertEqual(result['operation_id'], 'original-operation')
        self.assertEqual(result['operation_id_origin'], 'explicit')
        self.assertEqual(result['task_id'], 'task-1')
        self.assertEqual(result['step_id'], 'edit-1')
        self.assertTrue(result['agent_decision_marked'])
        for name, data in [('stdin', b'\x00stdin\xff'), ('stdout', b'\x00stdin\xffOUT'), ('stderr', b'ERR')]:
            self.assertEqual((archive / (name + '.bin')).read_bytes(), data)
            self.assertEqual(result['streams'][name]['bytes'], len(data))
            self.assertEqual(result['streams'][name]['sha256'], hashlib.sha256(data).hexdigest())
        self.assertEqual(result['host_rpc_calls'], {'status': 'unknown', 'count': None})
        self.assertGreaterEqual(result['elapsed_ns'], 0)

    def test_duplicate_invocation_refuses_before_second_process(self):
        marker = self.root / 'marker'
        code = f"from pathlib import Path;p=Path({str(marker)!r});p.write_text(p.read_text()+'x' if p.exists() else 'x')"
        args = self.args(code=code)
        benchmark.record(args)
        with self.assertRaises(benchmark.BenchmarkError):
            benchmark.record(args)
        self.assertEqual(marker.read_text(), 'x')

    def test_output_boundary_and_symlink_escape_are_rejected(self):
        for path in ['/tmp/forbidden-benchmark', '/Volumes/App/codex',
                     '/Volumes/App/codex/../outside', 'relative/archive']:
            with self.subTest(path=path), self.assertRaises(benchmark.BenchmarkError):
                benchmark.open_output(path, create=True)
        destination = self.root / 'destination'
        destination.mkdir()
        link = self.root / 'link'
        link.symlink_to(destination, target_is_directory=True)
        with self.assertRaises(OSError):
            benchmark.open_output(link / 'archive', create=True)
        self.assertFalse((destination / 'archive').exists())

    def test_explicit_separator_required_and_ids_cannot_be_paths(self):
        args = self.args()
        args.command = [sys.executable, '-c', 'pass']
        with self.assertRaises(benchmark.BenchmarkError):
            benchmark.record(args)
        for value in ['../escape', 'nested/id', '', '..']:
            args = self.args(invocation=value)
            with self.subTest(value=value), self.assertRaises(benchmark.BenchmarkError):
                benchmark.record(args)

    def test_no_implicit_stdin_and_input_file_is_recorded(self):
        args = self.args()
        result, archive = benchmark.record(args, io.BytesIO(b'must-not-be-read'))
        self.assertEqual((archive / 'stdin.bin').read_bytes(), b'')
        source = self.root / 'input.bin'
        source.write_bytes(b'explicit file')
        result, archive = benchmark.record(self.args('two', extra=('--input', str(source))))
        self.assertEqual((archive / 'stdin.bin').read_bytes(), b'explicit file')
        self.assertEqual(result['streams']['stdin']['bytes'], 13)

    def test_summary_separates_phases_kinds_decisions_and_unknown_rpc(self):
        benchmark.record(self.args('one', extra=('--decision',)))
        benchmark.record(self.args('two', phase='warm', kind='ack'))
        benchmark.record(self.args('three', phase='warm', kind='poll', code='import sys;sys.exit(7)'))
        summary = benchmark.summarize(self.root / 'archive')
        self.assertEqual(summary['totals']['process_invocations'], 3)
        self.assertEqual(summary['totals']['cli_process_invocations'], 3)
        self.assertEqual(summary['totals']['ack_invocations'], 1)
        self.assertEqual(summary['totals']['poll_invocations'], 1)
        self.assertEqual(summary['totals']['agent_decisions_marked'], 1)
        self.assertEqual(summary['totals']['host_rpc_calls']['status'], 'unknown')
        self.assertEqual(summary['phases']['cold']['latency_samples'], 1)
        self.assertEqual(summary['phases']['warm']['latency_samples'], 2)
        self.assertEqual(summary['phases']['warm']['exit_classes']['undetermined'], 1)
        self.assertEqual(summary['tokens']['status'], 'not_measured')

    def test_nearest_rank_is_fixed_and_does_not_interpolate(self):
        self.assertIsNone(benchmark.nearest_rank([], .50))
        self.assertEqual(benchmark.nearest_rank([99], .95), 99)
        self.assertEqual(benchmark.nearest_rank([40, 10, 30, 20], .50), 20)
        self.assertEqual(benchmark.nearest_rank(list(range(1, 21)), .95), 19)

    def test_archive_tampering_is_not_silently_counted(self):
        _, archive = benchmark.record(self.args())
        (archive / 'stdout.bin').write_bytes(b'changed')
        with self.assertRaises(benchmark.BenchmarkError):
            benchmark.summarize(self.root / 'archive')

    def test_raw_file_symlink_is_rejected_by_summary(self):
        _, archive = benchmark.record(self.args())
        destination = self.root / 'external'
        destination.write_bytes(b'OUT')
        (archive / 'stdout.bin').unlink()
        (archive / 'stdout.bin').symlink_to(destination)
        with self.assertRaises(OSError):
            benchmark.summarize(self.root / 'archive')

    def test_launch_failure_has_complete_archive_without_fake_success(self):
        args = self.args()
        args.command = ['--', str(self.root / 'does-not-exist')]
        result, _ = benchmark.record(args)
        self.assertIsNone(result['returncode'])
        self.assertEqual(result['exit_class'], 'launch_failed')
        summary = benchmark.summarize(self.root / 'archive')
        self.assertEqual(summary['phases']['cold']['latency_samples'], 0)
        self.assertEqual(summary['totals']['recorded_attempts'], 1)
        self.assertEqual(summary['totals']['process_invocations'], 0)

    def test_incomplete_archive_is_reported_separately(self):
        _, archive = benchmark.record(self.args())
        (archive / 'result.json').unlink()
        summary = benchmark.summarize(self.root / 'archive')
        self.assertFalse(summary['complete_archive'])
        self.assertEqual(summary['complete_invocations'], 0)
        self.assertEqual(summary['incomplete_invocations'], ['one'])

    def test_parser_requires_explicit_phase_and_kind(self):
        with self.assertRaises(SystemExit):
            benchmark.parser().parse_args(['record', '--output-dir', str(self.root),
                                          '--task-id', 'task', '--step-id', 'step', '--', 'unused'])


if __name__ == '__main__':
    unittest.main()
