#!/usr/bin/env python3
"""Regression tests for the read-only candidate verifier; no Cargo invocation."""

from __future__ import annotations

import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import verify_acceptance_candidate as verifier


class CandidateVerifierTests(unittest.TestCase):
    def setUp(self):
        base = Path(os.environ.get(
            "CELL_ACCEPTANCE_TEST_TMP", "/Volumes/App/codex/acceptance-candidate-verifier/tmp"))
        base.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(prefix="candidate-", dir=base)
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.workspace = self.root / "workspace"
        self.workspace.mkdir()
        self.artifacts = self.root / "artifacts"
        self.artifacts.mkdir()
        self.source = self.workspace / "source.rs"
        self.source.write_text("frozen author source\n")
        self.protected = self.workspace / "Cargo.lock"
        self.protected.write_text("frozen lock\n")
        self.tool = self.workspace / "check.py"
        self.tool.write_text("# frozen checker\n")
        self.binary = self.artifacts / "test-binary"
        self.binary.write_bytes(b"\x00frozen candidate binary\xff")
        self.manifest = self.root / "source-frozen.json"
        self.listing = self.root / "tests.list.txt"
        self.data = {
            "workspace": str(self.workspace),
            "sources_sha256": {"source.rs": self.digest(self.source)},
            "protected_manifest_toolchain_sha256": {"Cargo.lock": self.digest(self.protected)},
            "tool_source_sha256": {"check.py": self.digest(self.tool)},
            "status": "existing metadata is not an acceptance result",
        }

    @staticmethod
    def digest(path):
        return hashlib.sha256(path.read_bytes()).hexdigest()

    def run_cli(self, data=None, *options):
        self.manifest.write_text(json.dumps(self.data if data is None else data))
        before = {path: path.read_bytes() for path in
                  (self.manifest, self.source, self.protected, self.tool, self.binary)}
        result = subprocess.run(
            [sys.executable, str(Path(verifier.__file__)), str(self.manifest),
             "--workspace", str(self.workspace), *map(str, options)],
            capture_output=True, text=True, env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"},
            check=False)
        self.assertEqual(result.stderr, "")
        for path, contents in before.items():
            self.assertEqual(path.read_bytes(), contents, str(path))
        return result.returncode, json.loads(result.stdout)

    def with_tests(self):
        self.data["expected_tests"] = ["module::save", "module::undo"]
        self.listing.write_text("module::undo: test\nmodule::save: test\n\n2 tests, 0 benchmarks\n")

    def test_existing_unversioned_input_is_verified_read_only(self):
        code, report = self.run_cli()
        self.assertEqual(code, 0)
        self.assertTrue(report["inputsVerified"])
        self.assertIsNone(report["testListComplete"])
        self.assertEqual(sum(report["checkedFileCounts"].values()), 3)
        self.assertIn("No build, test execution, real CAS, runtime or GUI", report["scope"])

    def test_supported_explicit_version(self):
        self.data["version"] = 1
        self.assertEqual(self.run_cli()[0], 0)

    def test_unknown_or_wrong_type_version_rejected(self):
        for value in (2, True, "1", None):
            with self.subTest(value=value):
                self.data["version"] = value
                self.assertEqual(self.run_cli()[0], 2)
        self.data.pop("version")
        self.data["schema_version"] = 1
        self.assertEqual(self.run_cli()[0], 2)

    def test_wrong_source_protected_and_tool_rejected(self):
        for path in (self.source, self.protected, self.tool):
            with self.subTest(path=path):
                old = path.read_bytes()
                path.write_bytes(b"different input")
                code, report = self.run_cli()
                self.assertEqual(code, 1)
                self.assertFalse(report["inputsVerified"])
                self.assertIn("SHA256 mismatch", report["errors"][0])
                path.write_bytes(old)

    def test_missing_empty_or_wrong_type_hash_group_rejected(self):
        for key in ("sources_sha256", "protected_manifest_toolchain_sha256", "tool_source_sha256"):
            for value in (None, {}, [], "hash"):
                with self.subTest(key=key, value=value):
                    data = copy.deepcopy(self.data)
                    data[key] = value
                    self.assertEqual(self.run_cli(data)[0], 2)

    def test_absent_tool_map_is_explicitly_not_listed(self):
        del self.data["tool_source_sha256"]
        code, report = self.run_cli()
        self.assertEqual(code, 0)
        self.assertTrue(report["inputsVerified"])
        self.assertEqual(report["toolSourceCoverage"], "not-listed")
        self.assertEqual(report["checkedFileCounts"]["tool_source_sha256"], 0)

    def test_absent_source_and_protected_maps_still_rejected(self):
        for key in ("sources_sha256", "protected_manifest_toolchain_sha256"):
            with self.subTest(key=key):
                data = copy.deepcopy(self.data)
                del data[key]
                self.assertEqual(self.run_cli(data)[0], 2)

    def test_malformed_sha_rejected(self):
        for value in ("a" * 63, "a" * 65, "A" * 64, "g" * 64, 123, None):
            with self.subTest(value=value):
                self.data["sources_sha256"]["source.rs"] = value
                self.assertEqual(self.run_cli()[0], 2)

    def test_wrong_workspace_rejected_even_when_files_match(self):
        self.data["workspace"] = str(self.artifacts)
        code, report = self.run_cli()
        self.assertEqual(code, 2)
        self.assertIn("workspace mismatch", report["errors"][0])

    def test_workspace_alias_and_non_normalized_workspace_rejected(self):
        alias = self.root / "alias"
        alias.symlink_to(self.workspace, target_is_directory=True)
        for value in (str(alias), str(self.workspace) + "/../workspace"):
            with self.subTest(value=value):
                self.data["workspace"] = value
                self.assertEqual(self.run_cli()[0], 2)

    def test_source_paths_reject_traversal_absolute_and_non_normalized(self):
        outside = self.root / "outside.rs"
        outside.write_bytes(self.source.read_bytes())
        for name in ("../outside.rs", str(outside), "./source.rs", "sub/../source.rs",
                     "sub//file", "source.rs/", "", "sub\\file", "source.rs\x00"):
            with self.subTest(name=name):
                self.data["sources_sha256"] = {name: self.digest(outside)}
                self.assertEqual(self.run_cli()[0], 2)

    def test_symlink_escape_rejected_for_files_and_parent_directories(self):
        (self.workspace / "outside").symlink_to(self.artifacts, target_is_directory=True)
        (self.workspace / "link.rs").symlink_to(self.binary)
        for name in ("link.rs", "outside/test-binary"):
            with self.subTest(name=name):
                self.data["sources_sha256"] = {name: self.digest(self.binary)}
                code, report = self.run_cli()
                self.assertEqual(code, 2)
                self.assertIn("escapes root", report["errors"][0])

    def test_directory_and_missing_file_rejected(self):
        for name in ("missing", "directory"):
            with self.subTest(name=name):
                (self.workspace / "directory").mkdir(exist_ok=True)
                self.data["sources_sha256"] = {name: "0" * 64}
                self.assertEqual(self.run_cli()[0], 2)

    def test_binary_verified_only_under_explicit_root(self):
        self.data["artifacts_sha256"] = {str(self.binary): self.digest(self.binary)}
        self.assertEqual(self.run_cli()[0], 2)
        self.assertEqual(self.run_cli(None, "--artifact-root", self.artifacts)[0], 0)
        self.binary.write_bytes(b"wrong actual binary")
        code, report = self.run_cli(None, "--artifact-root", self.artifacts)
        self.assertEqual(code, 1)
        self.assertIn("artifacts_sha256", report["errors"][0])

    def test_relative_binary_and_artifact_escape(self):
        self.data["artifacts_sha256"] = {"test-binary": self.digest(self.binary)}
        self.assertEqual(self.run_cli(None, "--artifact-root", self.artifacts)[0], 0)
        for name in (str(self.source), "../workspace/source.rs"):
            with self.subTest(name=name):
                self.data["artifacts_sha256"] = {name: self.digest(self.source)}
                self.assertEqual(self.run_cli(None, "--artifact-root", self.artifacts)[0], 2)
        (self.artifacts / "escaped-binary").symlink_to(self.source)
        self.data["artifacts_sha256"] = {"escaped-binary": self.digest(self.source)}
        self.assertEqual(self.run_cli(None, "--artifact-root", self.artifacts)[0], 2)

    def test_exact_test_list_and_positive_counts(self):
        self.with_tests()
        code, report = self.run_cli(None, "--test-list", self.listing)
        self.assertEqual(code, 0)
        self.assertTrue(report["testListComplete"])
        self.assertEqual(report["testList"]["listed"], 2)

    def test_multiple_binary_summaries_or_tests_after_summary_rejected(self):
        self.with_tests()
        for text in (
                "0 tests, 0 benchmarks\nmodule::save: test\nmodule::undo: test\n2 tests, 0 benchmarks\n",
                "module::save: test\n1 test, 0 benchmarks\nmodule::undo: test\n1 test, 0 benchmarks\n",
                "module::save: test\nmodule::undo: test\n2 tests, 0 benchmarks\n0 tests, 0 benchmarks\n",
                "module::save: test\n1 test, 0 benchmarks\nmodule::undo: test\n"):
            with self.subTest(text=text):
                self.listing.write_text(text)
                code, report = self.run_cli(None, "--test-list", self.listing)
                self.assertEqual(code, 2)
                self.assertFalse(report["inputsVerified"])

    def test_empty_expected_or_actual_list_never_verified(self):
        self.with_tests()
        self.data["expected_tests"] = []
        self.assertEqual(self.run_cli(None, "--test-list", self.listing)[0], 2)
        self.data["expected_tests"] = ["module::save"]
        for text in ("", "0 tests, 0 benchmarks\n"):
            self.listing.write_text(text)
            code, report = self.run_cli(None, "--test-list", self.listing)
            self.assertEqual(code, 2)
            self.assertFalse(report["inputsVerified"])

    def test_missing_extra_and_substring_names_do_not_match(self):
        self.with_tests()
        self.listing.write_text("module::save_more: test\nmodule::undo: test\n2 tests, 0 benchmarks\n")
        code, report = self.run_cli(None, "--test-list", self.listing)
        self.assertEqual(code, 1)
        self.assertFalse(report["testListComplete"])
        self.assertEqual(report["testList"]["missing"], ["module::save"])
        self.assertEqual(report["testList"]["extra"], ["module::save_more"])

    def test_test_options_must_be_paired(self):
        self.listing.write_text("a: test\n1 test, 0 benchmarks\n")
        self.assertEqual(self.run_cli(None, "--test-list", self.listing)[0], 2)
        self.with_tests()
        self.assertEqual(self.run_cli()[0], 2)

    def test_duplicate_or_malformed_expected_names_rejected(self):
        self.with_tests()
        for expected in (["same", "same"], [""], [3], "test", ["test name"], ["test\x00"]):
            with self.subTest(expected=expected):
                self.data["expected_tests"] = expected
                self.assertEqual(self.run_cli(None, "--test-list", self.listing)[0], 2)

    def test_forged_summary_duplicate_names_and_execution_logs_rejected(self):
        self.with_tests()
        for text in ("module::save: test\n2 tests, 0 benchmarks\n",
                     "module::save: test\n", "module::save: test\n1 test, 1 benchmark\n",
                     "module::save: test\nmodule::save: test\n2 tests, 0 benchmarks\n",
                     "test result: ok. 0 passed; 0 failed; 2 filtered out\n",
                     "running 2 tests\ntest module::save ... ok\n"):
            with self.subTest(text=text):
                self.listing.write_text(text)
                self.assertEqual(self.run_cli(None, "--test-list", self.listing)[0], 2)

    def test_duplicate_json_keys_and_wrong_json_root_rejected(self):
        for text in ('{"workspace":"a","workspace":"b"}', '[]', '{"version":NaN}', '{'):
            with self.subTest(text=text):
                self.manifest.write_text(text)
                with self.assertRaises((verifier.InvalidInput, ValueError)):
                    verifier.load_manifest(self.manifest)


if __name__ == "__main__":
    unittest.main()
