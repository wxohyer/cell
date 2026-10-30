"""S1's four shared original caps and exact Hot/Cold factories stay closed."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

PARENT = "project/src/reference_format.rs"
SCHEMA = "project/src/reference_format/schema.rs"
CODEC = "project/src/reference_format/codec.rs"
SOURCES = (PARENT, SCHEMA, CODEC)
CONSTANTS = (
    "pub(crate) const HOT_WORK_UNITS: u64 = 256 << 20;",
    "pub(crate) const HOT_STAGED_BYTES: u64 = 64 << 20;",
    "pub(crate) const HOT_RESIDENT_BYTES: u64 = 64 << 20;",
    "pub(crate) const COLD_RESIDENT_BYTES: u64 = 256 << 20;",
)
CHECKER = ROOT = ROWS = None


def configured_suite(checker, artifact_root, rows):
    global CHECKER, ROOT, ROWS
    CHECKER, ROOT, ROWS = checker, Path(artifact_root), rows
    return unittest.defaultTestLoader.loadTestsFromTestCase(S1BudgetConstantsTests)


class S1BudgetConstantsTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=ROOT / "tmp", prefix="s1-caps-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.original = {p: (ROOT / "fixture" / p).read_text() for p in SOURCES}
        self.reset()

    def reset(self):
        for relative, text in self.original.items():
            target = self.root / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text)

    def errors(self):
        return CHECKER.enum_parameter_header_inventory_errors(
            self.root, ROWS, {"formats": ROWS, "non_envelope_version_types": []})

    def replace(self, path, old, new):
        self.reset()
        self.assertIn(old, self.original[path])
        (self.root / path).write_text(self.original[path].replace(old, new, 1))

    def append(self, path, source):
        self.reset()
        (self.root / path).write_text(self.original[path] + "\n" + source + "\n")

    def test_actual_source_and_constant_whitespace_are_accepted(self):
        self.assertEqual(self.errors(), [])
        for declaration in CONSTANTS:
            with self.subTest(declaration=declaration):
                self.replace(CODEC, declaration,
                             declaration.replace("const ", "const /* same cap */ ")
                             .replace(" << ", "  <<  "))
                self.assertEqual(self.errors(), [])

    def test_each_original_value_type_visibility_and_presence_are_frozen(self):
        for declaration in CONSTANTS:
            for replacement in (
                declaration.replace("= 256", "= 257").replace("= 64", "= 65"),
                declaration.replace("u64", "usize"),
                declaration.replace("pub(crate) ", ""),
                declaration.replace("pub(crate)", "pub"),
                '#[cfg(feature="extra")]\n' + declaration,
                "", declaration + "\n" + declaration,
            ):
                with self.subTest(declaration=declaration, replacement=replacement):
                    self.replace(CODEC, declaration, replacement)
                    self.assertTrue(self.errors())
        self.replace(CODEC, CONSTANTS[0] + "\n    " + CONSTANTS[1],
                     CONSTANTS[1] + "\n    " + CONSTANTS[0])
        self.assertTrue(self.errors())

    def test_budget_cannot_add_unknown_or_alias_constants(self):
        for addition in (
            "const EXTRA: u64 = 1;",
            'const EXTRA: &str = "literal decoy";',
            "const ALIAS: u64 = Self::HOT_WORK_UNITS;",
            "type Alias = u64;",
            "static EXTRA: u64 = 1;",
        ):
            with self.subTest(addition=addition):
                self.replace(CODEC, CONSTANTS[-1], CONSTANTS[-1] + "\n" + addition)
                self.assertTrue(self.errors())
        self.replace(CODEC, CONSTANTS[0],
                     CONSTANTS[0].replace("256 << 20", "Self::COLD_RESIDENT_BYTES"))
        self.assertTrue(self.errors())

    def test_other_impls_cannot_declare_even_the_reviewed_constants(self):
        for owner, path in (("ObjectBatch", CODEC), ("Role", SCHEMA)):
            for declaration in (CONSTANTS[0], "const EXTRA: u64 = 1;"):
                with self.subTest(owner=owner, declaration=declaration):
                    self.replace(path, "impl " + owner + " {",
                                 "impl " + owner + " {\n" + declaration)
                    self.assertTrue(self.errors())
        self.append(CODEC, "impl Budget { " + CONSTANTS[0] + " }")
        self.assertTrue(self.errors())
        self.append(SCHEMA, "impl Budget { " + "\n".join(CONSTANTS) + " }")
        self.assertTrue(self.errors())

    def test_shadowing_aliases_and_nested_constants_remain_rejected(self):
        for declaration in CONSTANTS:
            name = declaration.split("const ", 1)[1].split(":", 1)[0]
            for path in SOURCES:
                with self.subTest(name=name, path=path):
                    self.append(path, 'const ' + name + ': &str = "shadow";')
                    self.assertTrue(self.errors())
        for addition in (
            "use foreign as Budget;", "type Budget = foreign::Budget;",
            "use foreign::HOT_WORK_UNITS;",
        ):
            with self.subTest(addition=addition):
                self.append(CODEC, addition)
                self.assertTrue(self.errors())
        for addition in (
            "const HOT_WORK_UNITS: u64 = 1;", "type Alias = Budget;",
            "use foreign as Budget;",
        ):
            with self.subTest(nested=addition):
                self.replace(CODEC, "pub fn hot() -> Self {",
                             "pub fn hot() -> Self {\n" + addition)
                self.assertTrue(self.errors())

    def test_hot_and_cold_bind_every_original_axis_and_exact_cap_reference(self):
        for old, new in (
            ("work: Self::HOT_WORK_UNITS,", "work: 256 << 20,"),
            ("staged: Self::HOT_STAGED_BYTES,", "staged: Self::HOT_RESIDENT_BYTES,"),
            ("resident: Self::HOT_RESIDENT_BYTES,", "resident: Self::COLD_RESIDENT_BYTES,"),
            ("resident: Self::COLD_RESIDENT_BYTES,", "resident: 256 << 20,"),
            ("visits: 1_000_000,", "visits: 1_000_001,"),
            ("logical_io: 2 << 30,", "logical_io: 3 << 30,"),
            ("work: 16 << 30,", "work: 17 << 30,"),
            ("staged: 2 << 30,", "staged: 3 << 30,"),
            ("visits: 256,", "visits: 257,"),
            ("logical_io: 64 << 20,", "logical_io: 65 << 20,"),
        ):
            with self.subTest(old=old, new=new):
                self.replace(CODEC, old, new)
                self.assertTrue(self.errors())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--temp-root", type=Path, required=True)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    root = args.root.resolve()
    checker_path = root / "scripts/check_format_baseline.py"
    spec = importlib.util.spec_from_file_location("_cell_s1_format_checker", checker_path)
    checker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(checker)
    registry_path = root / "docs/architecture/format-baseline-registry.json"
    registry = json.loads(registry_path.read_text())
    rows = [row for row in registry["formats"] if row.get("enum_parameter_header") is not None]
    args.temp_root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.temp_root, prefix="s1-format-") as directory:
        scratch = Path(directory)
        (scratch / "tmp").mkdir()
        for relative in SOURCES:
            target = scratch / "fixture" / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes((root / relative).read_bytes())
        result = unittest.TextTestRunner(verbosity=2).run(configured_suite(checker, scratch, rows))
    summary = {
        "status": "PASS" if result.wasSuccessful() else "FAIL",
        "test_groups": result.testsRun,
        "failures": len(result.failures),
        "errors": len(result.errors),
        "actual_source_sha256": {p: hashlib.sha256((root / p).read_bytes()).hexdigest() for p in SOURCES},
        "checker_sha256": hashlib.sha256(checker_path.read_bytes()).hexdigest(),
        "registry_sha256": hashlib.sha256(registry_path.read_bytes()).hexdigest(),
        "Rust_compilation_backend_GUI": "NOT_RUN",
    }
    if args.output:
        args.output.write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    return 0 if result.wasSuccessful() else 1


if __name__ == "__main__":
    raise SystemExit(main())
