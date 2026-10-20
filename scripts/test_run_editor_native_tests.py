#!/usr/bin/env python3
"""Mocked native test-entry regressions; no Cargo compiler or helper is executed."""
import json
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

import run_editor_native_tests as runner


TEST_ROOT = Path("/Volumes/App/codex/Cell-editor-regression/r32/script-tests")


class NativeTestEntryTests(unittest.TestCase):
    def setUp(self):
        TEST_ROOT.mkdir(parents=True, exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(prefix="entry-", dir=TEST_ROOT)
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.source = self.root / "source"
        (self.source / "app/cell_editor/src").mkdir(parents=True)
        (self.source / "app/cell_editor/src/lib.rs").write_text("")
        (self.source / "app/cell_editor/Cargo.toml").write_text("")
        self.output = self.root / "run"
        self.target = self.root / "target"
        self.calls = []
        self.test_returncode = 0
        self.change_helper_during_build = False
        self.artifact_mode = "normal"
        self.platform = "darwin"

    @property
    def host(self):
        return "aarch64-apple-darwin" if self.platform == "darwin" else "x86_64-unknown-linux-gnu"

    def args(self, *extra):
        return runner.arguments(["--output", str(self.output),
                                 "--target-dir", str(self.target), *extra])

    def prepare(self, target, profile, *, offline):
        self.calls.append(("prepare", target, profile, offline))
        path = target / "function-helper-signed" / profile / "cell-function-runner"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"signed final helper bytes")
        return path, runner.digest(path)

    def artifact(self, executable, **changes):
        value = {
            "reason": "compiler-artifact", "package_id": "path+file:///source#cell_editor@0.1.0",
            "manifest_path": str(self.source / "app/cell_editor/Cargo.toml"),
            "target": {"name": "cell_editor", "kind": ["cdylib", "rlib"],
                       "src_path": str(self.source / "app/cell_editor/src/lib.rs")},
            "profile": {"test": True}, "executable": str(executable),
        }
        value.update(changes)
        return value

    def process(self, argv, *, cwd, env, capture_output, text, errors):
        self.calls.append((list(argv), dict(env)))
        self.assertTrue(capture_output)
        self.assertTrue(text)
        self.assertEqual(errors, "replace")
        self.assertEqual(env["TMPDIR"], str(self.output / "tmp"))
        result = ""
        code = 0
        if argv[:2] == ["git", "rev-parse"]:
            result = "a" * 40 + "\n"
        elif argv[:2] == ["git", "status"]:
            result = " M app/cell_editor/src/lib.rs\n"
        elif argv[:2] == ["rustc", "-vV"]:
            result = f"rustc 1.99.0\nhost: {self.host}\n"
        elif argv[:2] == ["codesign", "--verify"]:
            self.assertNotIn(runner.PIN, env)
        elif argv[:2] == ["cargo", "build"]:
            self.assertEqual(self.platform, "linux")
            path = self.target / self.host / "debug/cell-function-runner"
            path.parent.mkdir(parents=True)
            path.write_bytes(b"linux helper")
            self.assertIn("native-process-profiles", argv)
            self.assertIn("--no-default-features", argv)
        elif argv[:2] == ["cargo", "test"]:
            relative = "Helpers" if self.platform == "darwin" else "libexec"
            copied_helper = self.output / relative / "cell-function-runner"
            self.assertTrue(copied_helper.is_file(), "copy helper before building its consumer")
            self.assertEqual(env[runner.PIN], runner.digest(copied_helper))
            self.assertEqual(env["CARGO_BUILD_TARGET"], self.host)
            self.assertIn("--locked", argv)
            self.assertIn("--no-run", argv)
            self.assertEqual(argv[argv.index("--target-dir") + 1], str(self.target))
            binary = self.target / self.host / "debug/deps/cell_editor-real-test"
            binary.parent.mkdir(parents=True, exist_ok=True)
            binary.write_bytes(b"actual compiler artifact bytes")
            irrelevant = self.artifact(binary, target={
                "name": "cell_editor", "kind": ["bin"],
                "src_path": str(self.source / "app/cell_editor/src/main.rs"),
            })
            dependency = self.artifact(binary, manifest_path=str(self.source / "other/Cargo.toml"))
            messages = [irrelevant, dependency, {"reason": "build-finished", "success": True}]
            if self.artifact_mode != "missing":
                messages.append(self.artifact(binary))
            if self.artifact_mode == "duplicate":
                messages.append(self.artifact(binary))
            result = "\n".join(json.dumps(message) for message in messages)
            if self.change_helper_during_build:
                copied_helper.chmod(0o755)
                copied_helper.write_bytes(b"changed")
        elif Path(argv[0]).parent == self.output / "bin":
            self.assertNotIn(runner.PIN, env, "pin is compile-time authority only")
            self.assertEqual(Path(argv[0]).read_bytes(), b"actual compiler artifact bytes")
            self.assertEqual(Path(argv[0]).stat().st_mode & 0o777, 0o555)
            code = self.test_returncode
            result = "original test output\n"
        else:
            self.fail(f"unexpected subprocess: {argv}")
        return subprocess.CompletedProcess(argv, code, result, "")

    def invoke(self, *extra):
        return runner.run_suite(self.args(*extra), process=self.process, platform=self.platform,
                                source_root=self.source, helper_preparer=self.prepare)

    def test_correct_order_copied_hash_and_original_test_returncode(self):
        self.test_returncode = 101
        with mock.patch.dict(os.environ, {runner.PIN: "untrusted inherited value"}):
            code, result = self.invoke("--offline", "--filter", "original::test", "--exact")
        self.assertEqual(code, 101)
        self.assertEqual(result["test_returncode"], 101)
        self.assertEqual(result["status"], "failed")
        command = result["commands"][-1]
        self.assertEqual(command["argv"][1:], ["original::test", "--exact",
                                              "--test-threads", "1", "--nocapture"])
        self.assertNotIn(runner.PIN, command["environment"])
        self.assertEqual(result["source_head"], "a" * 40)
        self.assertIn("not a complete source snapshot", result["source_scope"])
        self.assertEqual(result["helper"]["sha256"],
                         runner.digest(self.output / "Helpers/cell-function-runner"))
        self.assertEqual(result["test_binary"]["sha256"],
                         runner.digest(self.output / result["test_binary"]["relative_path"]))
        build = next(c for c in result["commands"] if c["argv"][:2] == ["cargo", "test"])
        self.assertIn("--offline", build["argv"])
        self.assertEqual(build["environment"][runner.PIN], result["helper"]["sha256"])
        self.assertTrue((self.output / "manifest.json").is_file())

    def test_no_run_stages_real_artifact_without_executing_it(self):
        code, result = self.invoke("--no-run")
        self.assertEqual(code, 0)
        self.assertEqual(result["status"], "built_not_run")
        self.assertIsNone(result["test_returncode"])
        self.assertFalse(any(Path(c["argv"][0]).parent == self.output / "bin"
                             for c in result["commands"]))

    def test_changed_copied_helper_refuses_execution_and_keeps_failure_manifest(self):
        self.change_helper_during_build = True
        code, result = self.invoke()
        self.assertEqual(code, 1)
        self.assertIn("helper changed while", result["error"])
        self.assertIsNone(result["test_returncode"])
        self.assertFalse((self.output / "bin").exists())

    def test_helper_preparer_digest_must_match_its_final_bytes(self):
        def changed(target, profile, *, offline):
            helper, expected = self.prepare(target, profile, offline=offline)
            helper.write_bytes(b"modified after hash")
            return helper, expected
        code, result = runner.run_suite(self.args(), process=self.process, platform="darwin",
                                        source_root=self.source, helper_preparer=changed)
        self.assertEqual(code, 1)
        self.assertIn("prepared helper changed", result["error"])
        self.assertFalse(any(c["argv"][:2] == ["cargo", "test"] for c in result["commands"]))

    def test_missing_or_ambiguous_real_libtest_artifact_is_rejected(self):
        for mode in ["missing", "duplicate"]:
            with self.subTest(mode=mode):
                self.output = self.root / mode
                self.artifact_mode = mode
                code, result = self.invoke()
                self.assertEqual(code, 1)
                self.assertIn("exactly one real Editor libtest", result["error"])
                self.assertIsNone(result["test_returncode"])

    def test_linux_uses_native_profiles_and_fixed_libexec_layout(self):
        self.platform = "linux"
        code, result = self.invoke()
        self.assertEqual(code, 0)
        self.assertEqual(result["helper"]["runtime_relative_path"], "../libexec/cell-function-runner")
        self.assertFalse(any(c["argv"][0] == "codesign" for c in result["commands"]))
        self.assertTrue(any(c["argv"][:2] == ["cargo", "build"] for c in result["commands"]))

    def test_existing_output_and_relative_paths_fail_without_reusing_files(self):
        self.output.mkdir()
        with self.assertRaisesRegex(runner.NativeTestError, "new directory"):
            self.invoke()
        with self.assertRaises(SystemExit):
            runner.arguments(["--output", "relative", "--target-dir", str(self.target)])
        with self.assertRaises(SystemExit):
            runner.arguments(["--output", str(self.root / "new"), "--target-dir", str(self.target),
                              "--exact"])
        self.assertFalse(self.calls)

    def test_default_macos_path_reuses_formal_preparer(self):
        with mock.patch.object(runner.mac, "prepare_function_helper", self.prepare):
            code, result = runner.run_suite(self.args("--no-run"), process=self.process,
                                            platform="darwin", source_root=self.source)
        self.assertEqual(code, 0)
        self.assertTrue(any(call[0] == "prepare" for call in self.calls))
        self.assertEqual(result["status"], "built_not_run")

    def test_signal_returncode_is_preserved_in_manifest(self):
        self.test_returncode = -9
        code, result = self.invoke()
        self.assertEqual(code, 137)
        self.assertEqual(result["test_returncode"], -9)
        self.assertEqual(result["status"], "failed")

    def test_stream_digest_matches_sha256_without_new_python_file_digest_api(self):
        data = b"native helper bytes\x00" * 100_000
        path = self.root / "digest-input"
        path.write_bytes(data)
        self.assertEqual(runner.digest(path), hashlib.sha256(data).hexdigest())


if __name__ == "__main__":
    unittest.main()
