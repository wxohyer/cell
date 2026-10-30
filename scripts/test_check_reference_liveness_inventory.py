"""只读 inventory/CAS 探针的独立负例；不把字节验证当作根枚举或删除授权。"""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location('liveness_inventory', Path(__file__).with_name('check_reference_liveness_inventory.py'))
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
ROOT = Path(__file__).resolve().parents[1]
QA = Path('/Volumes/App/codex/cell-p4-p6-prep-20261029/qa/p5-tests')
PROJECT = 'project:01a18316-ebe5-74e1-b2d3-e72c8fe21160'


class InventoryTests(unittest.TestCase):
    def setUp(self):
        QA.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(dir=QA)
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.payload = b'independent raw body oracle\x00\xff'
        self.digest = hashlib.sha256(self.payload).hexdigest()
        self.ref = dict(role='raw_body', version=3, project=PROJECT,
                        digest='blob:' + self.digest, length=len(self.payload))
        self.path = self.root / '.cell' / 'objects' / self.digest[:2] / self.digest
        self.path.parent.mkdir(parents=True)
        self.path.write_bytes(self.payload)

    def probe(self, refs=None, **limits):
        return MODULE.probe_references(self.root, [self.ref] if refs is None else refs, **limits)

    def assert_closed(self, result):
        self.assertEqual(result['root_coverage'], 'BLOCKED')
        self.assertIs(result['deletion_authorized'], False)

    def test_raw_bytes_identity_is_not_semantic_or_root_proof(self):
        before = {str(p.relative_to(self.root)): hashlib.sha256(p.read_bytes()).hexdigest()
                  for p in self.root.rglob('*') if p.is_file()}
        result = self.probe()
        self.assertEqual(result['probe_status'], 'PASS', result)
        self.assert_closed(result)
        self.assertEqual(len(result['objects']), 1)
        self.assertIs(result['objects'][0]['bytes_verified'], True)
        self.assertIs(result['objects'][0]['envelope_verified'], False)
        after = {str(p.relative_to(self.root)): hashlib.sha256(p.read_bytes()).hexdigest()
                 for p in self.root.rglob('*') if p.is_file()}
        self.assertEqual(before, after)

    def test_json_rejects_duplicate_keys_and_nonfinite_numbers(self):
        for text in ['{"role":1,"role":2}', '{"x":NaN}', '{"x":Infinity}', '{"x":-Infinity}', '{"x":1e999}', '{"x":-1e999}']:
            with self.subTest(text=text), self.assertRaises(MODULE.InventoryError):
                MODULE.loads_strict(text)

    def test_ref_identity_and_schema_fail_closed(self):
        mutations = [dict(version=True), dict(version=1), dict(version=2), dict(version=4), dict(version="3"), dict(length=True), dict(length=0),
                     dict(length=-1), dict(project='../escape'), dict(role='../raw_body'),
                     dict(digest='blob:' + self.digest.upper()), dict(extra='forbidden')]
        for mutation in mutations:
            with self.subTest(mutation=mutation):
                result = self.probe([dict(self.ref, **mutation)])
                self.assertEqual(result['probe_status'], 'FAIL', result)
                self.assertTrue(result['blockers'])
                self.assert_closed(result)
        for missing in self.ref:
            value = dict(self.ref)
            del value[missing]
            self.assertEqual(self.probe([value])['probe_status'], 'FAIL')

    def test_empty_explicit_refs_do_not_claim_coverage(self):
        result = self.probe([])
        self.assertEqual(result['probe_status'], 'FAIL')
        self.assert_closed(result)

    def test_corrupt_missing_and_truncated_cas_fail(self):
        for content in [b'wrong digest', self.payload[:-1]]:
            self.path.write_bytes(content)
            self.assertEqual(self.probe()['probe_status'], 'FAIL')
        self.path.unlink()
        self.assertEqual(self.probe()['probe_status'], 'FAIL')

    def test_cas_symlink_cannot_escape_project(self):
        external = self.root / 'external.bin'
        external.write_bytes(self.payload)
        self.path.unlink()
        self.path.symlink_to(external)
        self.assertEqual(self.probe()['probe_status'], 'FAIL')

    def test_independent_object_and_byte_limits(self):
        for limits in [dict(max_objects=0), dict(max_object_bytes=len(self.payload)-1),
                       dict(max_total_bytes=len(self.payload)-1)]:
            with self.subTest(limits=limits):
                result = self.probe(**limits)
                self.assertEqual(result['probe_status'], 'FAIL', result)
                self.assert_closed(result)

    def test_repeated_objects_still_consume_cumulative_read_budget(self):
        result = self.probe([self.ref, dict(self.ref)], max_total_bytes=2*len(self.payload)-1)
        self.assertEqual(result['probe_status'], 'FAIL')
        self.assertEqual(result['objects'], [])

    def test_typed_envelope_binds_role_project_and_version(self):
        envelope = dict(role='checkpoint', version=3, project=PROJECT, payload={})
        data = json.dumps(envelope).encode()
        digest = hashlib.sha256(data).hexdigest()
        path = self.root/'.cell'/'objects'/digest[:2]/digest
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        ref = dict(role='checkpoint', version=3, project=PROJECT, digest='blob:'+digest, length=len(data))
        self.assertEqual(self.probe([ref])['probe_status'], 'PASS')
        ref['role'] = 'published_commit'
        self.assertEqual(self.probe([ref])['probe_status'], 'FAIL')

    def test_registry_shape_and_claim_escalation_fail_closed(self):
        original = json.loads((ROOT/'scripts/data/reference-liveness-inventory.json').read_text())
        for key, value in [('inventory_version', True), ('inventory_version', 2),
                           ('root_coverage', 'COMPLETE'), ('deletion_authorized', True),
                           ('source_bindings', [None]), ('roles', [None])]:
            with self.subTest(key=key, value=value):
                mutated = dict(original, **{key:value})
                registry = self.root/'registry.json'
                registry.write_text(json.dumps(mutated))
                result = MODULE.check_inventory(ROOT, registry)
                self.assertEqual(result['inventory_status'], 'FAIL', result)
                self.assert_closed(result)

    def test_exact_saved_holder_closed_set_rejects_missing_duplicate_and_unknown(self):
        original = json.loads((ROOT/'scripts/data/reference-liveness-inventory.json').read_text())
        baseline = MODULE.check_inventory(ROOT)
        self.assertEqual(baseline['inventory_status'], 'PASS', baseline)
        self.assert_closed(baseline)
        holders = original['root_holders']
        selected = [row for row in holders if row['id'] == 'exact_saved_read_jobs']
        self.assertEqual(len(selected), 1)
        variants = {
            'missing': [row for row in holders if row['id'] != 'exact_saved_read_jobs'],
            'duplicate': holders + [dict(selected[0])],
            'unknown': [dict(row, id='unknown_saved_holder') if row['id'] == 'exact_saved_read_jobs' else row for row in holders],
        }
        for name, changed in variants.items():
            with self.subTest(mutation=name):
                registry = self.root/('holder-' + name + '.json')
                registry.write_text(json.dumps(dict(original, root_holders=changed)))
                result = MODULE.check_inventory(ROOT, registry)
                self.assertEqual(result['inventory_status'], 'FAIL', result)
                self.assertIn('INCOMPLETE_HOLDER_REGISTRY', [row['code'] for row in result['blockers']])
                self.assert_closed(result)

    def test_repository_inventory_never_authorizes_deletion(self):
        result = MODULE.check_inventory(ROOT)
        self.assert_closed(result)


if __name__ == '__main__':
    unittest.main()
