"""A2 exact codec child edge and non-wire allowance declaration regressions."""
import tempfile, unittest
from pathlib import Path

PARENT = 'project/src/reference_format.rs'
SCHEMA = 'project/src/reference_format/schema.rs'
CODEC = 'project/src/reference_format/codec.rs'
CHECKER = ROOT = ROWS = None


def configured_suite(checker, artifact_root, rows):
    global CHECKER, ROOT, ROWS
    CHECKER, ROOT, ROWS = checker, Path(artifact_root), rows
    return unittest.defaultTestLoader.loadTestsFromTestCase(ProjectionCommitmentBindingTests)


class ProjectionCommitmentBindingTests(unittest.TestCase):
    def test_31_exact_codec_child_exports_allowance_and_take_pair(self):
        originals = {p: (ROOT / 'fixture' / p).read_text() for p in (PARENT, SCHEMA, CODEC)}
        edge = 'mod projection_commitment;'
        export = 'pub(crate) use projection_commitment::{\n    JsonShapeBounds, LockedProjectionBudgets, RegularEventProjectionCommitment, RegularWalShape,\n};'
        self.assertIn(edge, originals[CODEC])
        self.assertIn(export, originals[CODEC])
        with tempfile.TemporaryDirectory(dir=ROOT / 'tmp', prefix='projection-commitment-') as temporary:
            root = Path(temporary)

            def errors(codec=None, parent=None):
                for path, original in originals.items():
                    target = root / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    value = codec if path == CODEC and codec is not None else parent if path == PARENT and parent is not None else original
                    target.write_text(value)
                return CHECKER.enum_parameter_header_inventory_errors(
                    root, ROWS, {'formats': ROWS, 'non_envelope_version_types': []})

            self.assertEqual(errors(), [])
            self.assertEqual(len(CHECKER._EPH_METHOD_PROFILE), 10)
            cases = [
                (edge, ''),
                (edge, edge + '\n' + edge),
                (edge, 'mod other_commitment;'),
                (edge, '#[path="other.rs"] mod projection_commitment;'),
                (edge, '#[cfg(feature="extra")] mod projection_commitment;'),
                (edge, 'mod projection_commitment {}'),
                (export, ''),
                (export, export + '\n' + export),
                (export, 'pub(crate) use foreign::{JsonShapeBounds, LockedProjectionBudgets, RegularEventProjectionCommitment, RegularWalShape};'),
                (export, 'pub(crate) use projection_commitment::*;'),
                (export, 'pub(crate) use projection_commitment::{JsonShapeBounds as Role, LockedProjectionBudgets, RegularEventProjectionCommitment, RegularWalShape};'),
                ('pub(crate) struct BudgetAllowance {', '#[derive(Serialize)]\npub(crate) struct BudgetAllowance {'),
                ('pub(crate) logical_io: u64,', 'pub(crate) logical_io: u128,'),
                ('pub(crate) fn checked_add(self, other: Self)', 'pub(crate) fn unchecked_add(self, other: Self)'),
                ('pub(crate) fn take_pair(', 'pub(crate) fn other_pair('),
                ('first: BudgetAllowance,', 'first: Option<BudgetAllowance>,'),
                ('pub fn cold() -> Self {', 'pub fn cold() -> Self { mod projection_commitment;'),
            ]
            for old, new in cases:
                with self.subTest(replacement=new):
                    self.assertIn(old, originals[CODEC])
                    self.assertTrue(errors(codec=originals[CODEC].replace(old, new, 1)))
            for addition in ['\nmod another;', '\nuse foreign as projection_commitment;', '\nconst require: fn(bool,&str)->Result<()> = |_,_| Ok(());', '\nimpl BudgetAllowance {}']:
                with self.subTest(addition=addition):
                    self.assertTrue(errors(codec=originals[CODEC] + addition))
            self.assertTrue(errors(parent=originals[PARENT] + '\n' + edge))
            self.assertEqual(errors(codec=originals[CODEC].replace(edge, 'mod /* exact child */ projection_commitment ;', 1)), [])
            self.assertEqual(errors(codec=originals[CODEC] + '\n#[cfg(test)] mod ignored { fn require() {} }'), [])
