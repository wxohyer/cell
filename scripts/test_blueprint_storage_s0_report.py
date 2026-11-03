#!/usr/bin/env python3
"""Exercise the portable S0 report CLI and its evidence-directory boundaries."""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

from blueprint_storage_s0_report import ROOT


SCRIPT = Path(__file__).with_name("blueprint_storage_s0_report.py")


class PortableS0ReportTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="cell-s0-report-")
        self.addCleanup(self.temporary.cleanup)
        self.base = Path(self.temporary.name).resolve()
        self.root = self.base / "task" / "qa" / "s0"
        self.root.mkdir(parents=True)
        self.run = self.make_run(self.root)

    def make_run(self, root):
        run = root / "run-1"
        sample = run / "600"
        sample.mkdir(parents=True)
        (sample / "recipe.json").write_text(json.dumps({
            "requested_nodes": 600,
            "construction_mode": "formal",
            "groups_cycle": ["title"],
            "edits": 1,
        }), encoding="utf-8")
        (sample / "events.jsonl").write_text(json.dumps({
            "stage": "cold_open", "error": "resident budget exceeded",
        }) + "\n", encoding="utf-8")
        (sample / "outcome.json").write_text(json.dumps({
            "passed_headless_sample": False, "error": "cold child failed",
        }), encoding="utf-8")
        return run

    def invoke(self, *, run=None, output=None, flag_root=None, env_root=None):
        run = self.run if run is None else run
        output = self.root / "report.json" if output is None else output
        command = [sys.executable, str(SCRIPT), "--run-root", str(run),
                   "--output", str(output)]
        if flag_root is not None:
            command += ["--task-root", str(flag_root)]
        environment = os.environ.copy()
        environment.pop("CELL_S0_ROOT", None)
        if env_root is not None:
            environment["CELL_S0_ROOT"] = str(env_root)
        return subprocess.run(command, env=environment, text=True,
                              capture_output=True, timeout=10)

    def test_default_root_matches_native_runner(self):
        runner = SCRIPT.parent.parent / "editor/blueprint/tests/blueprint_storage_s0.rs"
        match = re.search(r'const DEFAULT_ROOT: &str =\s*"([^"]+)";',
                          runner.read_text(encoding="utf-8"))
        self.assertIsNotNone(match, "Native runner must declare its default evidence root")
        self.assertEqual(ROOT, Path(match.group(1)))

    def test_env_root_accepts_runner_directory_and_preserves_product_failure(self):
        result = self.invoke(env_root=self.root)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads((self.root / "report.json").read_text(encoding="utf-8"))
        self.assertEqual(report["task_root"], str(self.root))
        self.assertFalse(report["samples"][0]["outcome"]["passed_headless_sample"])
        self.assertEqual(report["samples"][0]["terminal_and_failure_events"][0]["error"],
                         "resident budget exceeded")

    def test_cli_root_overrides_environment(self):
        result = self.invoke(flag_root=self.root, env_root=self.base / "missing-other-root")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_run_outside_root_is_rejected(self):
        outside_run = self.make_run(self.base / "outside")
        result = self.invoke(run=outside_run, env_root=self.root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("path escapes allowed root", result.stderr)
        self.assertFalse((self.root / "report.json").exists())

    def test_output_outside_root_is_rejected(self):
        output = self.base / "outside-report.json"
        result = self.invoke(output=output, env_root=self.root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("path escapes allowed root", result.stderr)
        self.assertFalse(output.exists())

    def test_existing_report_is_never_overwritten(self):
        output = self.root / "report.json"
        output.write_text("original evidence", encoding="utf-8")
        result = self.invoke(env_root=self.root)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(output.read_text(encoding="utf-8"), "original evidence")

    def test_input_symlink_cannot_escape_task_root(self):
        outside_run = self.make_run(self.base / "outside")
        linked_run = self.root / "linked-run"
        linked_run.symlink_to(outside_run, target_is_directory=True)
        result = self.invoke(run=linked_run, env_root=self.root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("path escapes allowed root", result.stderr)

    def test_output_symlink_is_not_followed(self):
        original = self.base / "original.txt"
        original.write_text("untouched", encoding="utf-8")
        output = self.root / "report.json"
        output.symlink_to(original)
        result = self.invoke(env_root=self.root)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(original.read_text(encoding="utf-8"), "untouched")

    def test_empty_or_relative_root_is_rejected(self):
        for value in ("", "relative-root"):
            with self.subTest(root=value):
                result = self.invoke(env_root=value)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("nonempty absolute task directory", result.stderr)


if __name__ == "__main__":
    unittest.main()
