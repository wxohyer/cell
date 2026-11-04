"""Explicit role/profile and exact failure-only diagnostic source bindings."""
from pathlib import Path
import tempfile
import unittest

PARENT = "project/src/reference_format.rs"
SCHEMA = "project/src/reference_format/schema.rs"
CODEC = "project/src/reference_format/codec.rs"
CHECKER = ROOT = ROWS = None
ROLE_CALL = 'encode_profile(\n        value,\n        cap,\n        (depth, items, string_bytes.min(cap as usize)),\n        b,\n    )'
RESIDENT = '''#[track_caller]
    pub fn resident(&mut self, n: u64) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        resident_trace::record(n, self.resident, std::panic::Location::caller());
        let remaining = self.resident;
        match Self::take(&mut self.resident, n, "decoded resident") {
            Ok(()) => Ok(()),
            Err(mut error) => {
                let caller = std::panic::Location::caller();
                error.message.push_str(&format!(
                    "; requested={n}; remaining={remaining}; caller={}:{}:{}",
                    caller.file(),
                    caller.line(),
                    caller.column(),
                ));
                Err(error)
            }
        }
    }'''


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

    def replace_decode(self, old, new):
        self.reset()
        source = self.original[CODEC]
        begin = source.index("pub(crate) fn decode<")
        end = source.index("\n#[derive(Clone, Default)]\npub(crate) struct ObjectBatch", begin)
        decoder = source[begin:end]
        self.assertIn(old, decoder)
        (self.root / CODEC).write_text(
            source[:begin] + decoder.replace(old, new, 1) + source[end:])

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

    def test_38_resident_attributes_remain_bound_to_its_complete_diagnostic_method(self):
        outer = '#[track_caller]'
        inner = '''#[cfg(not(target_arch = "wasm32"))]
        resident_trace::record'''
        resident = RESIDENT
        self.assertIn(resident, self.original[CODEC])
        self.assertEqual(self.errors(), [])
        for replacement in ['#[allow(dead_code)]', '#[cfg_attr(test, track_caller)]',
                            '#[cfg_attr(not(target_arch = "wasm32"), track_caller)]',
                            outer + "\n    " + outer, ""]:
            with self.subTest(outer=replacement):
                self.replace(CODEC, resident, resident.replace(outer, replacement))
                self.assertTrue(self.errors())
        for replacement in [
            "resident_trace::record",
            inner.replace('not(target_arch = "wasm32")',
                          'any(test, not(target_arch = "wasm32"))'),
            inner.replace('not(target_arch = "wasm32")',
                          'all(any(test, debug_assertions), not(target_arch = "wasm32"))'),
        ]:
            with self.subTest(inner=replacement):
                self.assertNotEqual(replacement, inner)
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
        self.replace(CODEC, resident, resident.replace("not(target_arch", "not( /* exact diagnostic */ target_arch"))
        self.assertEqual(self.errors(), [])

    def test_42_resident_diagnostics_preserve_take_failure_and_success_exactly(self):
        self.assertIn(RESIDENT, self.original[CODEC])
        self.assertEqual(self.errors(), [])
        cases = [
            ('Self::take(&mut self.resident, n, "decoded resident")',
             'Self::take(&mut self.resident, 0, "decoded resident")'),
            ('Self::take(&mut self.resident, n, "decoded resident")',
             'Self::take(&mut self.resident, n, "other resident")'),
            ('let remaining = self.resident;', 'let remaining = 0;'),
            ('Ok(()) => Ok(()),', 'Ok(()) => { self.resident += n; Ok(()) },'),
            ('Ok(()) => Ok(()),', 'Ok(()) => { let _ = format!("extra"); Ok(()) },'),
            ('Err(error)', 'Ok(())'),
            ('Err(error)', 'Err(budget("replacement failure"))'),
            ('let caller = std::panic::Location::caller();',
             'let caller = (|| std::panic::Location::caller())();'),
            ('caller.column(),', '0,'),
            ('error.message.push_str(&format!(',
             'error.code = crate::ProjectCommandErrorCode::InvalidRequest;\n'
             '                error.message.push_str(&format!('),
        ]
        for old, new in cases:
            with self.subTest(resident=old, replacement=new):
                self.assertIn(old, RESIDENT)
                self.replace(CODEC, RESIDENT, RESIDENT.replace(old, new, 1))
                self.assertTrue(self.errors())
        self.replace(CODEC, RESIDENT, RESIDENT.replace(
            'format!(', 'format /* exact failure-only site */ ! ('))
        self.assertEqual(self.errors(), [])

    def test_43_decoder_context_cannot_mask_charges_or_weaken_canonical_checks(self):
        self.assertEqual(self.errors(), [])
        cases = [
            ('b.resident(bytes.len() as u64).map_err(&decode_error)?;',
             'b.resident(0).map_err(&decode_error)?;'),
            ('b.resident(bytes.len() as u64).map_err(&decode_error)?;', ''),
            ('b.resident(native).map_err(decode_error)?;', ''),
            ('b.resident(native).map_err(decode_error)?;',
             'b.resident(native).unwrap_or_default();'),
            ('if role == Role::ImportProof {', 'if false {'),
            ('.checked_mul(32)', '.checked_mul(16)'),
            ('.checked_add(65536)', '.checked_add(0)'),
            ('b.stage(native)?;', ''),
            ('b.work(parse_and_compare)?;', ''),
            ('std::any::type_name::<T>()', 'std::any::type_name::<()>()'),
            ('; decode role={role:?}; type={}; bytes={}', '; decode type={}; bytes={}'),
            ('        error\n    };',
             '        crate::ProjectCommandError::invalid("replacement failure")\n    };'),
            ('serde_json::from_slice(bytes)', 'serde_json::from_slice(b"null")'),
            ('serde_json::to_writer(&mut compare, &value)',
             'serde_json::to_writer(&mut compare, &())'),
            ('require(compare.at == bytes.len(), "noncanonical object suffix")?;', ''),
            ('Ok(value)', 'let _ = format!("extra success site"); Ok(value)'),
        ]
        for old, new in cases:
            with self.subTest(decoder=old, replacement=new):
                self.replace_decode(old, new)
                self.assertTrue(self.errors())
        for name in ['column', 'decode_error', 'file', 'line', 'push_str']:
            with self.subTest(new_binding=name):
                self.replace(CODEC, self.original[CODEC], self.original[CODEC]
                             + '\nconst ' + name + ': &str = "shadow";\n')
                self.assertTrue(self.errors())
        self.replace_decode('format!(', 'format /* exact decode failure closure */ ! (')
        self.assertEqual(self.errors(), [])
