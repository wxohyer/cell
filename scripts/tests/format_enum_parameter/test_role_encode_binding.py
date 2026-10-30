"""Explicit role/profile and one test-only diagnostic attribute binding."""
from pathlib import Path
import tempfile
import unittest

PARENT = "project/src/reference_format.rs"
SCHEMA = "project/src/reference_format/schema.rs"
CODEC = "project/src/reference_format/codec.rs"
CHECKER = ROOT = ROWS = None
ROLE_CALL = 'encode_profile(\n        value,\n        cap,\n        (depth, items, string_bytes.min(cap as usize)),\n        b,\n    )'


def configured_suite(checker, artifact_root, rows):
    global CHECKER, ROOT, ROWS
    CHECKER, ROOT, ROWS = checker, Path(artifact_root), rows
    return unittest.defaultTestLoader.loadTestsFromTestCase(RoleEncodeBindingTests)


class RoleEncodeBindingTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=ROOT / "tmp", prefix="role-encode-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.original = {p: (ROOT / "fixture" / p).read_text() for p in (PARENT, SCHEMA, CODEC)}
        self.reset()

    def reset(self):
        for relative, text in self.original.items():
            path = self.root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)

    def errors(self):
        return CHECKER.enum_parameter_header_inventory_errors(
            self.root, ROWS, {"formats": ROWS, "non_envelope_version_types": []})

    def replace(self, path, old, new):
        self.reset()
        self.assertIn(old, self.original[path])
        (self.root / path).write_text(self.original[path].replace(old, new, 1))

    def test_36_role_not_numeric_cap_selects_profile_and_writer_identity(self):
        self.assertEqual(self.errors(), [])
        cases = [
            ("role != Role::RawBody && cap <= role.cap()", "true"),
            ("role != Role::RawBody && cap <= role.cap()", "cap <= 512 << 20"),
            (ROLE_CALL, "encode(value, cap, b)"),
            (ROLE_CALL, "encode_profile(value, cap, profile(Role::Diff), b)"),
            ("string_bytes.min(cap as usize)", "string_bytes"),
            ("let bytes = encode_for_role(&envelope, role, role.cap(), b)?;", "let bytes = encode(&envelope, role.cap(), b)?;"),
            ("let bytes = encode_for_role(&envelope, role, role.cap(), b)?;", "let bytes = encode_for_role(&envelope, Role::Diff, role.cap(), b)?;"),
            ("if role.cap() == CONTROL_BYTES", "if false"),
            ("(32, 100_000, 4096)", "(96, 16_000_000, cap as usize)"),
        ]
        for old, new in cases:
            with self.subTest(change=old):
                self.replace(CODEC, old, new)
                self.assertTrue(self.errors())
        self.replace(CODEC, ROLE_CALL, ROLE_CALL.replace("string_bytes.min", "string_bytes . min"))
        self.assertEqual(self.errors(), [])

    def test_37_original_formatter_preflight_counts_and_canonical_stability_remain_pinned(self):
        cases = [
            ('require(cap > 0 && cap <= 512 << 20, "JSON encode cap")?;', ""),
            ("crate::recovery_record_transport::audit_native_json(value, cap, depth, items, b.work)?", "0"),
            ('require(output.bytes.len() == len, "unstable JSON serializer")?;', ""),
            ("cap: cap.min(b.work)", "cap"),
            (".try_reserve_exact(len)", ".try_reserve_exact(512 << 20)"),
            ("serde_json::to_writer(&mut output, value).map_err(io)?;", "serde_json::to_writer(&mut output, &()).map_err(io)?;"),
        ]
        for old, new in cases:
            with self.subTest(change=old):
                self.replace(CODEC, old, new)
                self.assertTrue(self.errors())

    def test_38_resident_attributes_remain_bound_to_its_complete_native_debug_method(self):
        outer = '''#[cfg_attr(
        all(any(test, debug_assertions), not(target_arch = "wasm32")),
        track_caller
    )]'''
        inner = '''#[cfg(all(any(test, debug_assertions), not(target_arch = "wasm32")))]
        resident_trace::record'''
        resident = '''#[cfg_attr(
        all(any(test, debug_assertions), not(target_arch = "wasm32")),
        track_caller
    )]
    pub fn resident(&mut self, n: u64) -> Result<()> {
        #[cfg(all(any(test, debug_assertions), not(target_arch = "wasm32")))]
        resident_trace::record(n, self.resident, std::panic::Location::caller());
        Self::take(&mut self.resident, n, "decoded resident")
    }'''
        self.assertIn(resident, self.original[CODEC])
        self.assertEqual(self.errors(), [])
        for replacement in [outer.replace("track_caller", "allow(dead_code)"),
                            outer.replace('not(target_arch = "wasm32")', 'feature = "extra"'),
                            outer.replace("all(any(test,", "any(any(test,"), ""]:
            with self.subTest(outer=replacement):
                self.replace(CODEC, resident, resident.replace(outer, replacement))
                self.assertTrue(self.errors())
        for replacement in ["resident_trace::record", inner.replace("all(any(test,", "any(any(test,")]:
            with self.subTest(inner=replacement):
                self.replace(CODEC, resident, resident.replace(inner, replacement))
                self.assertTrue(self.errors())
        self.replace(CODEC, resident, resident.replace('Self::take(&mut self.resident, n, "decoded resident")', 'Ok(())'))
        self.assertTrue(self.errors())
        self.replace(SCHEMA, "pub(crate) struct Envelope<T> {", outer + "\npub(crate) struct Envelope<T> {")
        self.assertTrue(self.errors())
        self.replace(CODEC, "pub fn work(&mut self, n: u64)", outer + "\n    pub fn work(&mut self, n: u64)")
        self.assertTrue(self.errors())
        charged = resident.replace("resident_trace::record(n, self.resident, std::panic::Location::caller());",
                                   'resident_trace::record(n, self.resident, std::panic::Location::caller());\n        Self::take(&mut self.resident, n, "hidden charge")?;')
        self.replace(CODEC, resident, charged)
        self.assertTrue(self.errors())
        self.replace(CODEC, resident, resident.replace("all(any(test,", "all( /* exact diagnostic */ any(test,"))
        self.assertEqual(self.errors(), [])
