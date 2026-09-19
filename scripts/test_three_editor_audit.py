import importlib.util
from pathlib import Path
import unittest
import json
import tempfile
from unittest import mock

spec = importlib.util.spec_from_file_location("audit", Path(__file__).with_name("three_editor_audit.py"))
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


def fixture():
    lines = []
    for domain, counts, ops in [
        ("blueprint", [1, 100, 1000], ["value"]),
        ("ui", [1, 100, 1000], ["font_size", "slot_width"]),
        ("scene", [1, 100, 1000], ["transform_direct", "transform_editor_helper"]),
        ("scene-bg1000", [1], ["transform_direct", "transform_editor_helper"]),
    ]:
        lines.append(f"META,{domain},release,debug_assertions=false")
        for count in counts:
            lines.append(f"FIXTURE,{domain},{count},author_bytes=100,schema=3,project_revision=1")
            for op in ops:
                for i in range(2, 16):
                    a, b = (i, 15-i) if i < 14 else (1_000_000, 1_000_000)
                    lines.append(f"TRIAL,release,{domain},{count},{op},{i},{str(i>=14).lower()},"
                                 f"{a},{b},1,2,3,4,{a+b+10}")
                for i in range(2, 12):
                    lines.append(f"PURE,release,{domain},{count},{op},{i},5,1")
            lines.append(f"CHECK,{domain},{count},undo-redo-save-reopen,ok")
    return "\n".join(lines)


class AuditTests(unittest.TestCase):
    def test_runner_preserves_failed_exit_without_success_summary(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / audit.MANIFEST).write_text(json.dumps({"state": "complete",
                "identity": {"source_sha": "base", "generators": {}}, "outputs": {}}))
            (root / "blueprint").write_bytes(b"test binary")
            with mock.patch.object(audit, "git", return_value="base"), \
                 mock.patch.object(audit.subprocess, "run", return_value=mock.Mock(returncode=3)):
                with self.assertRaisesRegex(ValueError, "blueprint failed"):
                    audit.run(root, root, root / "out")
            record = json.loads((root / "out/execution.json").read_text())
            self.assertEqual(record["processes"]["blueprint"]["exit_code"], 3)
            self.assertFalse((root / "out/summary.json").exists())

    def test_detailed_excluded_and_transaction_summed_per_command(self):
        groups = audit.parse_log(fixture())
        self.assertEqual(len(groups), 17)
        g = groups[0]
        self.assertEqual(g["normal_count"], 12)
        self.assertEqual(g["metrics"]["transaction_us"]["p95"], 15)
        self.assertEqual(g["metrics"]["total_with_readback_us"]["p95"], 25)
        self.assertEqual(g["metrics"]["prepare_us"]["p50"], 7)

    def test_incomplete_duplicate_bad_flags_and_nonfinite_are_rejected(self):
        original = fixture()
        trial = next(line for line in original.splitlines() if line.startswith("TRIAL,"))
        for bad in [original.replace(trial + "\n", ""), original + "\n" + trial,
                    original.replace(",false,2,13,", ",false,nan,13,", 1),
                    original.replace(",false,2,13,", ",false,-2,13,", 1),
                    original.replace(",false,", ",unknown,", 1),
                    "\n".join(original.splitlines()[:-1]),
                    original.replace("debug_assertions=false", "debug_assertions=true", 1)]:
            with self.assertRaises(ValueError):
                audit.parse_log(bad)


if __name__ == "__main__":
    unittest.main()
