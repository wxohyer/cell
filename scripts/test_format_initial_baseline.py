"""Each envelope admits exactly its registered integer without version negotiation."""
import copy
import json
import unittest
import check_format_baseline as checker


DOCUMENT_V3_ENVELOPES = {'cell-document-project', 'cell.document-project.head'}


class ProjectEnvelopePolicyTests(unittest.TestCase):
    def setUp(self):
        self.rows = json.loads(checker.REGISTRY.read_text())['formats']

    def test_all_current_families_use_their_exact_integer_version(self):
        self.assertLessEqual(DOCUMENT_V3_ENVELOPES, {row['schema_id'] for row in self.rows})
        for row in self.rows:
            expected = 3 if row['schema_id'] in DOCUMENT_V3_ENVELOPES else 1
            self.assertTrue(checker.registry_version_policy(row), row['schema_id'])
            self.assertEqual(type(row['schema_version']), int)
            self.assertEqual(row['schema_version'], expected, row['schema_id'])

    def test_unknown_or_noninteger_versions_are_rejected_for_every_family(self):
        for original in self.rows:
            for version in [0, 1, 2, 3, 4, 8, True, 1.0, 3.0, '1', '3', '1.0', None]:
                if type(version) is int and version == original['schema_version']:
                    continue
                row = copy.deepcopy(original)
                row['schema_version'] = version
                self.assertFalse(checker.registry_version_policy(row), (row['schema_id'], version))

    def test_compatibility_negotiation_is_rejected_for_every_family(self):
        for original in self.rows:
            for field, value in [('supported_versions', [1]), ('supported_versions', [1, 2]),
                                 ('default_write_version', 1), ('capability_sets', {'1': None}),
                                 ('capability_sets', {'1': None, '2': ['removed-format-capability']})]:
                row = copy.deepcopy(original)
                row[field] = value
                self.assertFalse(checker.registry_version_policy(row), (row['schema_id'], field, value))

    def test_removed_migration_families_and_retired_rows_cannot_return(self):
        for original in self.rows:
            self.assertNotEqual(original.get('status'), 'retired')
            self.assertNotIn('migration', original['schema_id'])
        for changes in [dict(status='retired'),
                        dict(schema_id='cell.project.format_migration_result'),
                        dict(schema_id='cell.project_ui_author_delta_migration_journal')]:
            row = dict(self.rows[0], **changes)
            self.assertFalse(checker.registry_version_policy(row))

    def test_removed_compatibility_api_has_no_production_source_escape(self):
        checker.initial_baseline_source_self_test()

    def test_special_family_ownership_and_constants_are_still_pinned(self):
        for key, field, bad in [('cell-packed-project', 'constant_source', 'project/src/reference_format/schema.rs'),
                                ('cell.semantic_diff', 'version_constant', 'SEMANTIC_SCHEMA_VERSION'),
                                (checker.P3_WAL_FAMILY, 'version_constant', 'OBJECT_SCHEMA_VERSION')]:
            row = copy.deepcopy(next(r for r in self.rows if r['schema_id'] == key))
            row[field] = bad
            self.assertFalse(checker.registry_version_policy(row), key)


if __name__ == '__main__':
    unittest.main()
