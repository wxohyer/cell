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
            self.assertEqual(len(CHECKER._EPH_METHOD_PROFILE), 34)
            self.assertTrue({'decode', 'decode_envelope', 'read_with_context', 'Budget.note_decode'}.issubset(CHECKER._EPH_METHOD_PROFILE))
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

    def test_32_saved_decode_helpers_keep_identity_raw_read_and_cancel_guards(self):
        originals = {p: (ROOT / 'fixture' / p).read_text() for p in (PARENT, SCHEMA, CODEC)}
        source = originals[CODEC]
        with tempfile.TemporaryDirectory(dir=ROOT / 'tmp', prefix='saved-helper-') as temporary:
            root = Path(temporary)
            def errors(codec):
                for path, original in originals.items():
                    target = root / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_text(codec if path == CODEC else original)
                return CHECKER.enum_parameter_header_inventory_errors(
                    root, ROWS, {'formats': ROWS, 'non_envelope_version_types': []})
            self.assertEqual(errors(source), [])
            self.assertTrue({'decode_envelope', 'read_with_context'}.issubset(CHECKER._EPH_METHOD_PROFILE))
            # Independently delete each conjunct; no weaker identity predicate is accepted.
            for guard in ['envelope_role == role && ', ' && envelope_project == project', 'let (envelope_role, envelope_project) = binary::header(bytes).map_err(binary_error)?;']:
                with self.subTest(identity_guard=guard):
                    self.assertIn(guard, source)
                    self.assertTrue(errors(source.replace(guard, '', 1)))
            head = source.index('pub(crate) async fn read_with_context<')
            tail = source.index('fn decode_envelope<', head)
            helper = source[head:tail]
            raw = 'let bytes = read_raw_with_context(storage, reference, project, role, b, context).await?;'
            self.assertIn(raw, helper)
            self.assertTrue(errors(source[:head] + helper.replace(raw, 'let bytes = Vec::new();', 1) + source[tail:]))
            raw_guard = 'role != Role::RawBody'
            self.assertIn(raw_guard, helper)
            self.assertTrue(errors(source[:head] + helper.replace(raw_guard, 'true', 1) + source[tail:]))
            # Entry and final delivery guard the typed reader. The raw reader checks after I/O.
            gate = 'context.check(0).map_err(io)?;'
            self.assertEqual(helper.count(gate), 2)
            raw_head = source.index('async fn read_raw_with_context<')
            raw_tail = source.index('async fn read_loose_record<', raw_head)
            raw_reader = source[raw_head:raw_tail]
            self.assertEqual(raw_reader.count(gate), 1)
            self.assertTrue(errors(source[:raw_head] + raw_reader.replace(gate, '', 1) + source[raw_tail:]))
            starts = []; offset = 0
            while True:
                at = helper.find(gate, offset)
                if at < 0: break
                starts.append(at); offset = at + len(gate)
            for index, at in enumerate(starts):
                with self.subTest(cancel_gate=index):
                    changed = helper[:at] + helper[at + len(gate):]
                    self.assertTrue(errors(source[:head] + changed + source[tail:]))
            for addition in [
                '\nfn unknown_saved_helper() {}',
                '\nfn decode_envelope_shadow() {}',
                '\nuse foreign::decode_envelope;',
                '\nuse foreign::read_with_context;',
            ]:
                with self.subTest(extra_helper=addition):
                    self.assertTrue(errors(source + addition))
            self.assertEqual(errors(source.replace('fn decode_envelope<', 'fn /* same guarded helper */ decode_envelope<', 1)), [])
