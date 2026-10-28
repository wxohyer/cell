"""固定v1账本的一致性负例；合成fixture不代表产品验收。"""
import copy
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import contextlib
import verify_acceptance_ledger as ledger

QA = Path('/Volumes/App/codex/cell-p4-p6-prep-20261029/qa/p6-tests')

class LedgerTests(unittest.TestCase):
    def setUp(self):
        QA.mkdir(parents=True, exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(dir=QA)
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.artifact = self.put('binary', b'never execute this fixture')
        metadata = self.put_json('artifact.json', {'path': '/recorded/test-binary', 'sha256': self.artifact['sha256']})
        self.candidate = {'id': 'old', 'source': {'snapshot': self.put_json('source.json', {'revision':'original'}), 'revision':'original', 'scope':'explicit fixture'},
            'configuration': {'target':'native', 'profile':'test', 'features':[], 'toolchain':'1.99', 'record':self.put('config.txt', b'fixture configuration')},
            'build': {'status':'NOT_RUN', 'executions':[], 'reason':'not a build claim'},
            'artifacts':[{'id':'test', 'recorded_sha256':self.artifact['sha256'], 'record':metadata, 'actual_file':None}]}
        execution = self.execution('pass', ['/recorded/test-binary', 'reader_case', '--exact'], 0,
                                   'test reader_case ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored;\n')
        self.attempt = {'id':'old-pass', 'candidate':'old', 'mode':'executed', 'status':'PASS', 'reason':'exact fixture assertion',
            'evidence':{'kind':'test', 'executions':[execution], 'observations':[], 'assertion':'fixture test success', 'reviewer':'independent QA', 'test_names':['reader_case']},
            'inheritance':None, 'failure_receipts':[]}
        self.gate = {'id':'reader', 'claim_type':'test', 'platform':'native', 'backend':'NativeFs', 'scenario':'reader_case', 'scope':'fixture only', 'required':True, 'attempts':[self.attempt]}
        self.data = {'version':1, 'title':'synthetic negative cases', 'history_scope':'only listed fixture attempts', 'target_candidate':'old', 'candidates':[self.candidate], 'gates':[self.gate]}

    def put(self, name, value):
        (self.root / name).write_bytes(value)
        return {'path':name, 'sha256':hashlib.sha256(value).hexdigest()}
    def put_json(self, name, value):
        return self.put(name, json.dumps(value).encode())
    def execution(self, name, argv, code, text):
        return {'command':argv, 'exit_code':code, 'receipt':{'format':'combined', 'file':self.put_json(name+'.receipt.json', {'argv':argv, 'exit':code})},
                'logs':[self.put(name+'.log', text.encode())], 'artifact':'test'}
    def verify(self):
        return ledger.verify(self.data, self.root)
    def reject(self):
        with self.assertRaises(ledger.InvalidInput): self.verify()
    def inherited(self):
        new = copy.deepcopy(self.candidate)
        new['id'] = 'new'
        self.data['candidates'].append(new)
        self.data['target_candidate'] = 'new'
        attempt = {'id':'new-inherited', 'candidate':'new', 'mode':'inherited', 'status':'PASS', 'reason':'reviewed fixture delta', 'evidence':None,
            'inheritance':{'from_attempt':'old-pass', 'from_candidate':'old', 'delta_paths':['docs/note.md'], 'impact':'documentation only', 'reason':'no code changes', 'reviewer':'QA', 'review':self.put('review.txt', b'gate-specific fixture review'), 'replacement_gates':[], 'uncovered_axes':[]}, 'failure_receipts':[]}
        self.gate['attempts'].append(attempt)
        return attempt

    def test_exact_pass_is_consistency_only_and_missing_binary_stays_unverified(self):
        before = {p.name:p.read_bytes() for p in self.root.iterdir()}
        with patch('subprocess.run', side_effect=AssertionError('must never execute')), patch('os.system', side_effect=AssertionError('must never execute')):
            result = self.verify()
        self.assertTrue(result['ledgerVerified'])
        self.assertTrue(result['requiredTargetGatesAllReportedPass'])
        self.assertFalse(result['candidates']['old']['artifactBytesVerified'])
        self.assertEqual(before, {p.name:p.read_bytes() for p in self.root.iterdir()})

    def test_optional_actual_binary_bytes_verified_and_tamper_rejected(self):
        self.candidate['artifacts'][0]['actual_file'] = self.artifact
        self.assertTrue(self.verify()['candidates']['old']['artifactBytesVerified'])
        (self.root/'binary').write_bytes(b'tampered')
        self.reject()

    def test_strict_json_and_version_types(self):
        for raw in [b'{"version":1,"version":1}', b'{"x":NaN}', b'{"x":Infinity}', b'{"x":1e999}', b'{"x":-1e999}']:
            with self.subTest(raw=raw), self.assertRaises((ledger.InvalidInput, ValueError)):
                ledger.strict_json(raw)
        self.assertEqual(ledger.strict_json(b'{"finite":0.125}'), {'finite':0.125})
        self.candidate['source']['snapshot'] = self.put_json('source-finite.json', {'finite':0.125})
        self.assertTrue(self.verify()['ledgerVerified'])
        for version in [True, '1', 2]:
            self.data['version'] = version
            self.reject()

    def test_ref_inside_symlink_canonicalized_and_escape_rejected(self):
        ref = self.candidate['source']['snapshot']
        original = ref['path']
        for name in ['../source.json', str(self.root/'source.json')]:
            ref['path'] = name
            self.reject()
        ref['path'] = original
        (self.root/'link.json').symlink_to(self.root/'source.json')
        ref['path'] = 'link.json'
        result = self.verify()
        self.assertIn('source.json', result['checkedFiles'])
        self.assertNotIn('link.json', result['checkedFiles'])
        with tempfile.TemporaryDirectory(dir=QA) as outside:
            external = Path(outside)
            (external/'source.json').write_bytes((self.root/'source.json').read_bytes())
            (self.root/'outside.json').symlink_to(external/'source.json')
            ref['path'] = 'outside.json'
            self.reject()
            (self.root/'outside-dir').symlink_to(external, target_is_directory=True)
            ref['path'] = 'outside-dir/source.json'
            self.reject()

    def test_declared_argv_and_exit_must_match_original_receipt(self):
        execution = self.attempt['evidence']['executions'][0]
        execution['command'] = ['/recorded/test-binary', 'other', '--exact']
        self.reject()
        execution['command'] = ['/recorded/test-binary', 'reader_case', '--exact']
        execution['exit_code'] = 9
        self.reject()

    def test_exit_zero_assertion_failure_remains_in_history(self):
        failed = copy.deepcopy(self.attempt)
        failed.update(id='first-fail', status='FAIL', reason='reviewed assertion failed despite exit zero')
        failed['evidence']['assertion'] = 'expected content absent; assertion FAIL'
        self.gate['attempts'].insert(0, failed)
        result = self.verify()
        self.assertEqual([a['id'] for a in result['gates'][0]['failureHistory']], ['first-fail'])
        self.assertEqual(result['gates'][0]['reportedStatus'], 'PASS')

    def test_zero_tests_inputs_only_and_failed_logs_cannot_replace_test_pass(self):
        execution = self.attempt['evidence']['executions'][0]
        for content in [b'test result: ok. 0 passed; 0 failed;', b'inputsVerified=true', b'test reader_case ... ok\ntest result: FAILED. 1 failed;']:
            execution['logs'] = [self.put('changed.log', content)]
            self.reject()
        self.attempt['evidence']['kind'] = 'inputs'
        self.reject()

    def test_valid_same_gate_inheritance_keeps_original_source(self):
        self.inherited()
        result = self.verify()
        self.assertEqual(result['gates'][0]['evidenceMode'], 'inherited')
        self.assertEqual(result['gates'][0]['attempts'][-1]['inheritance']['from_candidate'], 'old')

    def test_inheritance_candidate_and_cross_gate_tamper_rejected(self):
        attempt = self.inherited()
        attempt['inheritance']['from_candidate'] = 'new'
        self.reject()
        attempt['inheritance']['from_candidate'] = 'old'
        self.gate['attempts'].remove(self.attempt)
        other = copy.deepcopy(self.gate)
        other.update(id='other-gate', attempts=[self.attempt])
        self.data['gates'].insert(0, other)
        self.reject()

    def test_hash_mismatch_and_unknown_schema_key_rejected(self):
        self.candidate['source']['snapshot']['sha256'] = '0'*64
        self.reject()
        self.candidate['source']['snapshot']['sha256'] = hashlib.sha256((self.root/'source.json').read_bytes()).hexdigest()
        self.data['execute'] = 'forbidden'
        self.reject()

    def test_cumulative_read_budget_charges_each_reference(self):
        reader = ledger.EvidenceReader(self.root)
        with patch.object(ledger, 'MAX_READ_BYTES', 5):
            self.put('small', b'abc')
            self.assertEqual(reader.read('small', 'first'), b'abc')
            self.assertEqual(reader.bytes, 3)
            with self.assertRaises(ledger.InvalidInput): reader.read('small', 'repeat')
            self.assertEqual(reader.bytes, 3)

    def test_cli_ledger_and_evidence_share_total_read_budget(self):
        encoded = json.dumps(self.data).encode()
        self.put('ledger.json', encoded)
        with patch.object(ledger, 'MAX_READ_BYTES', len(encoded)), contextlib.redirect_stdout(io.StringIO()) as out:
            result = ledger.main(['ledger.json', '--evidence-root', str(self.root)])
        self.assertEqual(result, 2)
        self.assertIs(json.loads(out.getvalue())['ledgerVerified'], False)

    def test_cli_invalid_input_returns_exact_failure_code(self):
        self.put('invalid.json', b'{"version":true}')
        with contextlib.redirect_stdout(io.StringIO()) as out:
            result = ledger.main(['invalid.json', '--evidence-root', str(self.root)])
        self.assertEqual(result, 2)
        self.assertIs(json.loads(out.getvalue())['ledgerVerified'], False)

if __name__ == '__main__': unittest.main()
