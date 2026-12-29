import tempfile
import unittest
from pathlib import Path

from scripts import build_pgo


class BuildPgoTests(unittest.TestCase):
    def test_merge_rustflags_preserves_existing(self) -> None:
        merged = build_pgo.merge_rustflags(
            "-Ctarget-cpu=native",
            ["-Cprofile-generate=/tmp/pgo dir"],
        )
        self.assertIn("-Ctarget-cpu=native", merged)
        self.assertIn("'-Cprofile-generate=/tmp/pgo dir'", merged)

    def test_build_cargo_command_handles_features_and_target(self) -> None:
        cmd = build_pgo.build_cargo_command(
            package="cell_editor",
            bin_name="cell_editor_desktop",
            profile="pgo",
            features="headless-runtime",
            no_default_features=True,
            target_triple="aarch64-apple-darwin",
        )
        self.assertEqual(
            cmd,
            [
                "cargo",
                "build",
                "--profile",
                "pgo",
                "-p",
                "cell_editor",
                "--bin",
                "cell_editor_desktop",
                "--no-default-features",
                "--features",
                "headless-runtime",
                "--target",
                "aarch64-apple-darwin",
            ],
        )

    def test_find_llvm_profdata_in_sysroot(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            sysroot = Path(tmp)
            tool = sysroot / "lib" / "rustlib" / "aarch64-apple-darwin" / "bin" / "llvm-profdata"
            tool.parent.mkdir(parents=True, exist_ok=True)
            tool.write_text("#!/bin/sh\n")
            tool.chmod(0o755)
            self.assertEqual(build_pgo.find_llvm_profdata(sysroot), tool)

    def test_dry_run_succeeds(self) -> None:
        rc = build_pgo.main(["--package", "eui_studio", "--dry-run"])
        self.assertEqual(rc, 0)


if __name__ == "__main__":
    unittest.main()
