"""P1 envelope opt-in and distinct migration guard remain narrow closed families."""
import copy
import json
import unittest
import check_format_baseline as checker


class ProjectEnvelopePolicyTests(unittest.TestCase):
    def setUp(self):
        self.rows = json.loads(checker.REGISTRY.read_text())['formats']
        self.manifest = copy.deepcopy(next(r for r in self.rows if r['schema_id'] == 'cell-project'))

    def test_two_project_envelopes_preserve_v1_creation_and_explicit_v2(self):
        for key in checker.P1_ENVELOPES:
            self.assertTrue(checker.registry_version_policy(next(r for r in self.rows if r['schema_id'] == key)))

    def test_unknown_version_and_silent_v2_default_rejected(self):
        for field, value in [('schema_version', 2), ('supported_versions', [1, 2, 3]),
                             ('supported_versions', [2]), ('default_write_version', 2),
                             ('schema_version', True), ('default_write_version', True),
                             ('supported_versions', [True, 2])]:
            row = copy.deepcopy(self.manifest)
            row[field] = value
            self.assertFalse(checker.registry_version_policy(row), (field, value))

    def test_missing_duplicate_unknown_or_v1_capability_rejected(self):
        cap = checker.P1_CAPABILITY
        for value in [{'1': None, '2': []}, {'1': None, '2': [cap, cap]},
                      {'1': None, '2': ['future']}, {'1': [cap], '2': [cap]},
                      {'1': None}, {'1': None, '2': None}]:
            row = copy.deepcopy(self.manifest)
            row['capability_sets'] = value
            self.assertFalse(checker.registry_version_policy(row), value)

    def test_runtime_ui_remains_exactly_the_existing_v2(self):
        row = copy.deepcopy(next(r for r in self.rows if r['schema_id'] == 'cell.ui_runtime'))
        self.assertTrue(checker.registry_version_policy(row))
        for version in [1, 3]:
            row['schema_version'] = version
            self.assertFalse(checker.registry_version_policy(row))

    def test_migration_journal_v2_is_a_separate_narrow_family(self):
        key = 'cell.project_ui_author_delta_migration_journal'
        row = copy.deepcopy(next(r for r in self.rows if r['schema_id'] == key))
        self.assertTrue(checker.registry_version_policy(row))
        self.assertEqual(row['type'], 'MigrationJournalV2')
        self.assertEqual(row['version_constant'], 'MIGRATION_JOURNAL_SCHEMA_VERSION')
        for version in [1, 3, True]:
            altered = copy.deepcopy(row)
            altered['schema_version'] = version
            self.assertFalse(checker.registry_version_policy(altered))
        row['supported_versions'] = [1, 2]
        self.assertFalse(checker.registry_version_policy(row))

    def test_ordinary_publication_and_terminal_do_not_gain_v2(self):
        for typ in ['Journal', 'TerminalIndex', 'ProjectFormatMigrationProof']:
            row = copy.deepcopy(next(r for r in self.rows if r.get('type') == typ))
            self.assertTrue(checker.registry_version_policy(row))
            row['schema_version'] = 2
            self.assertFalse(checker.registry_version_policy(row), typ)

    def test_other_families_cannot_copy_project_opt_in(self):
        for key in ['cell.prefab', 'cell.ui', 'cell.blueprint_program']:
            row = copy.deepcopy(next(r for r in self.rows if r['schema_id'] == key))
            self.assertTrue(checker.registry_version_policy(row))
            row['supported_versions'] = [1, 2]
            self.assertFalse(checker.registry_version_policy(row))


if __name__ == '__main__':
    unittest.main()
