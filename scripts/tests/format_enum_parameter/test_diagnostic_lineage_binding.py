"""Exact Native diagnostic and read-lineage edges, without a general cfg/macro grant."""
from pathlib import Path
import tempfile
import unittest

PARENT = "project/src/reference_format.rs"
SCHEMA = "project/src/reference_format/schema.rs"
CODEC = "project/src/reference_format/codec.rs"
NATIVE_DEBUG_MODULE = '''#[cfg(not(target_arch = "wasm32"))]
mod resident_trace;'''
NATIVE_TEST_MODULE = '''#[cfg(all(test, not(target_arch = "wasm32")))]
mod visit_trace;'''
CHECKER = ROOT = ROWS = None


def configured_suite(checker, artifact_root, rows):
    global CHECKER, ROOT, ROWS
    CHECKER, ROOT, ROWS = checker, Path(artifact_root), rows
    return unittest.defaultTestLoader.loadTestsFromTestCase(DiagnosticLineageBindingTests)


class DiagnosticLineageBindingTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=ROOT / "tmp", prefix="diagnostic-lineage-")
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

    def test_39_only_one_exact_native_debug_diagnostic_module_is_reviewed(self):
        self.assertEqual(self.errors(), [])
        self.assertIn(NATIVE_TEST_MODULE, self.original[CODEC])
        changes = [
            "", NATIVE_DEBUG_MODULE + "\n" + NATIVE_DEBUG_MODULE,
            NATIVE_DEBUG_MODULE.replace("resident_trace", "foreign_trace"),
            NATIVE_DEBUG_MODULE.replace('not(target_arch = "wasm32")', 'feature = "extra"'),
            NATIVE_DEBUG_MODULE.replace('not(target_arch = "wasm32")',
                                        'any(test, not(target_arch = "wasm32"))'),
            NATIVE_DEBUG_MODULE.replace('not(target_arch = "wasm32")',
                                        'all(test, not(target_arch = "wasm32"))'),
            NATIVE_DEBUG_MODULE.replace('not(target_arch = "wasm32")',
                                        'all(any(test, debug_assertions), not(target_arch = "wasm32"))'),
            NATIVE_DEBUG_MODULE.replace("mod resident_trace;", '#[path="foreign.rs"] mod resident_trace;'),
            "mod resident_trace;",
        ]
        for new in changes:
            with self.subTest(module=new):
                self.assertNotEqual(new, NATIVE_DEBUG_MODULE)
                self.replace(CODEC, NATIVE_DEBUG_MODULE, new)
                self.assertTrue(self.errors())
        self.reset()
        (self.root / PARENT).write_text(self.original[PARENT] + "\n" + NATIVE_DEBUG_MODULE)
        self.assertTrue(self.errors())
        self.replace(CODEC, NATIVE_TEST_MODULE,
                     NATIVE_TEST_MODULE.replace("all(test,", "all(any(test, debug_assertions),"))
        self.assertTrue(self.errors())
        self.replace(CODEC, NATIVE_DEBUG_MODULE,
                     NATIVE_DEBUG_MODULE.replace("mod resident_trace;", "mod /* exact edge */ resident_trace ;"))
        self.assertEqual(self.errors(), [])

    def test_40_diagnostic_attributes_and_format_macros_are_method_specific(self):
        outer = '#[cfg_attr(not(target_arch = "wasm32"), track_caller)]'
        self.assertEqual(self.errors(), [])
        self.replace(CODEC, "pub fn work(&mut self, n: u64) -> Result<()> {",
                     'pub fn work(&mut self, n: u64) -> Result<()> {\n        let _ = format!("unreviewed");')
        self.assertTrue(self.errors())
        self.replace(CODEC, "pub fn io(&mut self, n: u64)", outer + "\n    pub fn io(&mut self, n: u64)")
        self.assertTrue(self.errors())
        self.replace(CODEC,
                     '"job phase escrow unavailable; phase={:?}; requested[visits,logical_io,work,stage,resident]={:?}; remaining[visits,logical_io,work,stage,resident]={:?}"',
                     '"other escrow message {:?} {:?} {:?}"')
        self.assertTrue(self.errors())
        self.replace(CODEC, "pub fn visit(&mut self) -> Result<()> {",
                     'pub fn visit(&mut self) -> Result<()> {\n        let _ = format!("extra");')
        self.assertTrue(self.errors())
        self.replace(CODEC, "scoped.phase = self.phase;", "scoped.phase = VisitPhase::Other;")
        self.assertTrue(self.errors())
        self.replace(CODEC, "self.resident -= resident;", "self.resident = resident;")
        self.assertTrue(self.errors())
        self.replace(SCHEMA, "pub(crate) struct ObjectRef {", outer + "\npub(crate) struct ObjectRef {")
        self.assertTrue(self.errors())
        self.replace(CODEC, "pub fn io(&mut self, n: u64)",
                     '#[cfg_attr(feature="unreviewed", allow(dead_code))]\n    pub fn io(&mut self, n: u64)')
        self.assertTrue(self.errors())
        # Stage is now one independently approved complete diagnostic method;
        # attribution changes and changing the actual charge are still refused.
        for old, new in [
            ('Self::take(&mut self.staged, n, "staging")', 'Ok(())'),
            ('Self::take(&mut self.staged, n, "staging")',
             'Self::take(&mut self.staged, 0, "staging")'),
            ('resident_trace::record_stage(n, self.staged, std::panic::Location::caller());',
             'resident_trace::record_stage(0, self.staged, std::panic::Location::caller());'),
            ('resident_trace::record_stage(n, self.staged, std::panic::Location::caller());',
             'resident_trace::record_stage(n, self.resident, std::panic::Location::caller());'),
        ]:
            with self.subTest(stage_diagnostic=new):
                self.replace(CODEC, old, new)
                self.assertTrue(self.errors())
        self.replace(CODEC,
                     'resident_trace::record_stage(n, self.staged, std::panic::Location::caller());',
                     'resident_trace :: record_stage (n, self.staged, std::panic::Location::caller());')
        self.assertEqual(self.errors(), [])

    def test_41_read_lineage_parent_edge_and_exports_do_not_open_new_aliases(self):
        edge = "mod read_lineage;"
        export = "pub(crate) use read_lineage::{PhysicalReadCapture, PhysicalReadObservation};"
        self.assertIn(edge, self.original[PARENT])
        self.assertIn(export, self.original[PARENT])
        self.assertEqual(self.errors(), [])
        for old, new in [
            (edge, ""), (edge, edge + "\n" + edge),
            (edge, "mod foreign_lineage;"),
            (edge, '#[cfg(feature="extra")] mod read_lineage;'),
            (edge, '#[path="foreign.rs"] mod read_lineage;'),
            (edge, "mod read_lineage {}"), (export, ""),
            (export, export + "\n" + export), (export, "pub(crate) use read_lineage::*;"),
            (export, "pub(crate) use foreign::{PhysicalReadCapture, PhysicalReadObservation};"),
            (export, "pub(crate) use read_lineage::{PhysicalReadCapture as Role, PhysicalReadObservation};"),
        ]:
            with self.subTest(replacement=new):
                self.replace(PARENT, old, new)
                self.assertTrue(self.errors())
        self.replace(PARENT, edge, "mod /* exact lineage edge */ read_lineage ;")
        self.assertEqual(self.errors(), [])
        warm_edge = "pub(crate) mod warm_image_lookup;"
        self.assertIn(warm_edge, self.original[PARENT])
        for replacement in ["", warm_edge + "\n" + warm_edge,
                            "pub(crate) mod foreign_lookup;",
                            '#[cfg(feature="extra")] ' + warm_edge,
                            '#[path="foreign.rs"] ' + warm_edge,
                            "pub(crate) mod warm_image_lookup {}"]:
            with self.subTest(warm_edge=replacement):
                self.replace(PARENT, warm_edge, replacement)
                self.assertTrue(self.errors())
        self.replace(PARENT, warm_edge,
                     "pub(crate) mod /* exact warm edge */ warm_image_lookup ;")
        self.assertEqual(self.errors(), [])
