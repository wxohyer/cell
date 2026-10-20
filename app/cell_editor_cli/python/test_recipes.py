"""Run packaged recipes against controlled subprocess delivery faults, no Host."""
import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent
HOST = '00000000-0000-4000-8000-000000000001'


def reply(intent, value, code=0, effect='not_applicable'):
    return {'schema_id': 'cell.agent_reply', 'schema_version': 1, 'intent': intent,
            'completion': 'succeeded' if code == 0 else 'failed', 'effect': effect,
            'delivery': 'full', 'exit_code': code, 'operation': value.get('operation'),
            'source': None, 'durability': {}, 'next_actions': [], 'result': value}


class RecipeDeliveryTests(unittest.TestCase):
    def setUp(self):
        root = Path('/Volumes/App/codex/Cell-editor-cli/agent/a5/recipe-tests')
        root.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(dir=root)
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.cli = self.root / 'fake cli 中文'
        self.log = self.root / 'argv.jsonl'
        self.plan = self.root / 'reviewed.json'
        self.plan.write_text(json.dumps(reply('prepare', {'receipt': {'state': 'completed',
            'result': {'prepared': '00000000-0000-4000-8000-000000000002',
                       'context': {'host_startup': HOST}, 'review': {'changes': [{'reviewed': True}]}}}})))
        self.query = self.root / 'query.json'
        self.query.write_text('{"asset":"asset:00000000-0000-4000-8000-000000000003"}')

    def fake(self, output, stderr=b'', code=0):
        source = (f'#!{sys.executable}\nimport json,sys\n'
                  f'with open({str(self.log)!r},"a") as f:f.write(json.dumps(sys.argv[1:])+"\\n")\n'
                  'sys.stdin.buffer.read()\n'
                  f'sys.stdout.buffer.write({output!r})\n'
                  f'sys.stderr.buffer.write({stderr!r})\n'
                  f'raise SystemExit({code})\n')
        self.cli.write_text(source)
        self.cli.chmod(0o755)

    def run_recipe(self, name, *args):
        environment = dict(os.environ, PYTHONDONTWRITEBYTECODE='1')
        return subprocess.run([sys.executable, str(ROOT / 'recipes' / name), '--cli', str(self.cli),
                               '--session', HOST, *args], capture_output=True, env=environment, timeout=15)

    def test_complete_apply_without_original_hint_retains_known_prefix_and_never_saves(self):
        original = reply('edit', {'operation': 'original-apply', 'receipt': {'state': 'completed',
                         'result': {'command_id': 'accepted-command', 'status': 'accepted_in_session',
                                    'changes': [{'complete': 'known diff'}]}}}, effect='accepted_in_session')
        raw = json.dumps(original).encode() + b'\n'
        self.fake(raw)
        process = self.run_recipe('edit_property.py', 'apply-reviewed', '--reviewed-plan', str(self.plan))
        self.assertEqual(process.returncode, 7, process.stderr)
        records = json.loads(process.stdout)
        self.assertEqual(len(records), 1)
        self.assertEqual(records[0]['envelope'], original)
        self.assertEqual(base64.b64decode(records[0]['stdout_base64']), raw)
        self.assertIn(b'continuation_context', process.stderr)
        commands = self.log.read_text().splitlines()
        self.assertEqual(len(commands), 1)
        self.assertIn('apply', json.loads(commands[0]))

    def test_zero_exit_with_truncated_stdout_is_local_failure_and_keeps_both_streams(self):
        raw, diagnostic = b'{"schema_id":"cell.agent_reply",', b'original CLI diagnostic\n'
        self.fake(raw, diagnostic)
        process = self.run_recipe('read_project.py', '--query', str(self.query))
        self.assertEqual(process.returncode, 7, process.stderr)
        record = json.loads(process.stdout)
        self.assertEqual(base64.b64decode(record['stdout_base64']), raw)
        self.assertEqual(base64.b64decode(record['stderr_base64']), diagnostic)
        self.assertIsNone(record['envelope'])
        self.assertEqual(len(self.log.read_text().splitlines()), 1)


if __name__ == '__main__':
    unittest.main()
