"""Regression checks for the authored manifest gate, without touching real packs."""
import copy
import json
from pathlib import Path
import unittest

from generate_icons import unique_object, validate_manifest


class ManifestGateTests(unittest.TestCase):
    def setUp(self):
        self.manifest = json.loads((Path(__file__).resolve().parent.parent / "icons/packs/test/manifest.json").read_text())

    def test_baseline_identity_and_version_are_required(self):
        for field in ("format_generation", "schema_id", "schema_version"):
            manifest = copy.deepcopy(self.manifest)
            del manifest[field]
            with self.subTest(missing=field), self.assertRaises(AssertionError):
                validate_manifest(manifest)
        for field, value in (("format_generation", "old"), ("schema_id", "cell.material"), ("schema_version", 2), ("schema_version", True)):
            manifest = copy.deepcopy(self.manifest)
            manifest[field] = value
            with self.subTest(field=field, value=value), self.assertRaises(AssertionError):
                validate_manifest(manifest)

    def test_real_fixture_schema_is_accepted(self):
        validate_manifest(self.manifest)

    def test_duplicate_json_aliases_are_rejected_before_generation(self):
        with self.assertRaises(AssertionError):
            json.loads('{"aliases":{"old":"actions/save","old":"actions/copy"}}', object_pairs_hook=unique_object)

    def test_unknown_fields_at_every_level_are_rejected(self):
        for level in ("manifest", "icon", "source", "variant"):
            manifest = copy.deepcopy(self.manifest)
            item = manifest["icons"][0]
            if level == "manifest":
                target = manifest
            elif level == "icon":
                target = item
            elif level == "source":
                target = item["source"]
            else:
                item["variants"] = [{"logical_size": 16, "source": item["source"].copy()}]
                target = item["variants"][0]
            target["mistyped-option"] = True
            with self.subTest(level=level), self.assertRaises(AssertionError):
                validate_manifest(manifest)

    def test_normalizable_and_unsafe_paths_are_rejected(self):
        for path in ("./assets/sample.svg", "assets/../sample.svg", "/sample.svg", "assets//sample.svg", "C:/sample.svg", 'assets/a".svg'):
            manifest = copy.deepcopy(self.manifest)
            manifest["icons"][0]["source"]["path"] = path
            with self.subTest(path=path), self.assertRaises(AssertionError):
                validate_manifest(manifest)

    def test_duplicate_variant_sizes_and_mixed_formats_are_rejected(self):
        item = self.manifest["icons"][0]
        variant = {"logical_size": 16, "source": item["source"].copy()}
        item["variants"] = [variant, variant.copy()]
        with self.assertRaises(AssertionError):
            validate_manifest(self.manifest)
        item["variants"] = [variant]
        variant["source"]["kind"] = "png" if item["source"]["kind"] == "svg" else "svg"
        with self.assertRaises(AssertionError):
            validate_manifest(self.manifest)


if __name__ == "__main__":
    unittest.main()
