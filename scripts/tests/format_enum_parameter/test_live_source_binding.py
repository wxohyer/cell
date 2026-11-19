"""Exact R1b live_source parent edge; no new format or global module permission."""
import tempfile, unittest
from pathlib import Path

PARENT = 'project/src/reference_format.rs'
SCHEMA = 'project/src/reference_format/schema.rs'
CODEC = 'project/src/reference_format/codec.rs'
CHECKER = ROOT = ROWS = None


def configured_suite(checker, artifact_root, rows):
    global CHECKER, ROOT, ROWS
    CHECKER, ROOT, ROWS = checker, Path(artifact_root), rows
    return unittest.defaultTestLoader.loadTestsFromTestCase(LiveSourceBindingTests)


class LiveSourceBindingTests(unittest.TestCase):
    def test_30_exact_live_source_edge_and_reexport_no_shadow_escape(self):
        originals = {p: (ROOT / 'fixture' / p).read_text() for p in (PARENT, SCHEMA, CODEC)}
        edge = 'mod live_source;'
        export = 'pub(crate) use live_source::{LiveSource, ProjectionSource};'
        self.assertIn(edge, originals[PARENT])
        self.assertIn(export, originals[PARENT])
        with tempfile.TemporaryDirectory(dir=ROOT / 'tmp', prefix='live-source-') as temporary:
            root = Path(temporary)

            def errors(parent=None, codec=None):
                for path, original in originals.items():
                    target = root / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    value = parent if path == PARENT and parent is not None else codec if path == CODEC and codec is not None else original
                    target.write_text(value)
                return CHECKER.enum_parameter_header_inventory_errors(
                    root, ROWS, {'formats': ROWS, 'non_envelope_version_types': []})

            self.assertEqual(errors(), [])
            self.assertEqual(len(CHECKER._EPH_METHOD_PROFILE), 25)
            self.assertTrue({'decode', 'decode_envelope', 'read_with_context', 'Budget.note_decode'}.issubset(CHECKER._EPH_METHOD_PROFILE))
            cases = [
                (edge, ''),
                (edge, edge + '\n' + edge),
                (edge, 'mod other_source;'),
                (edge, '#[path="other.rs"] mod live_source;'),
                (edge, '#[cfg(feature="extra")] mod live_source;'),
                (edge, 'mod live_source {}'),
                (export, ''),
                (export, export + '\n' + export),
                (export, 'pub(crate) use foreign::{LiveSource, ProjectionSource};'),
                (export, 'pub(crate) use live_source::*;'),
                (export, 'pub(crate) use live_source::{LiveSource as Role, ProjectionSource};'),
            ]
            for old, new in cases:
                with self.subTest(replacement=new):
                    self.assertTrue(errors(parent=originals[PARENT].replace(old, new, 1)))
            self.assertTrue(errors(parent=originals[PARENT] + '\nmod another;'))
            self.assertTrue(errors(parent=originals[PARENT] + '\nuse foreign as live_source;'))
            self.assertTrue(errors(codec=originals[CODEC] + '\nconst require: fn(bool,&str)->Result<()> = |_,_| Ok(());'))
            self.assertEqual(errors(parent=originals[PARENT].replace(edge, 'mod /* exact reviewed edge */ live_source ;', 1)), [])
