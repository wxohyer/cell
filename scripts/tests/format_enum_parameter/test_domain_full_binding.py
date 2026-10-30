"""D1 explicit wire/nonce helper binding adversaries; not runtime semantic proof."""
from pathlib import Path
import tempfile
import unittest

PARENT = "project/src/reference_format.rs"
SCHEMA = "project/src/reference_format/schema.rs"
CODEC = "project/src/reference_format/codec.rs"
CHECKER = ROOT = ROWS = None


def configured_suite(checker, artifact_root, rows):
    global CHECKER, ROOT, ROWS
    CHECKER, ROOT, ROWS = checker, Path(artifact_root), rows
    return unittest.defaultTestLoader.loadTestsFromTestCase(DomainFullBindingTests)


class DomainFullBindingTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=ROOT / "tmp", prefix="domain-full-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.original = {p: (ROOT / "fixture" / p).read_text() for p in (PARENT, SCHEMA, CODEC)}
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

    def test_33_full_variant_source_nullable_keys_and_no_delta_remain_exact(self):
        self.assertEqual(self.errors(), [])
        source = self.original[SCHEMA]
        begin = source.index("    DomainFull {")
        end = source.index("    SavedSelection {", begin)
        full = source[begin:end]
        self.assertEqual(full.count('#[serde(deserialize_with = "required_option")]'), 2)
        cases = [
            ("source: FrozenResourceSource,", "source: Option<FrozenResourceSource>,"),
            ("source: FrozenResourceSource,", ""),
            ('#[serde(deserialize_with = "required_option")]\n        allocation:', "allocation:"),
            ('#[serde(deserialize_with = "required_option")]\n        saved_image_at_creation:', "saved_image_at_creation:"),
            ("allocation: Option<cell_id::CellId>,", '#[serde(default)] allocation: Option<cell_id::CellId>,'),
            ("codec: CodecIdentity,", "codec: CodecIdentity, delta: ObjectRef,"),
            ("before_revision: u64,", "before_revision: u32,"),
            ("reverse_diff: ObjectRef,", "reverse_diff: Option<ObjectRef>,"),
        ]
        for old, new in cases:
            with self.subTest(change=new):
                self.assertIn(old, full)
                self.reset()
                (self.root / SCHEMA).write_text(source[:begin] + full.replace(old, new, 1) + source[end:])
                self.assertTrue(self.errors())
        self.replace(SCHEMA, "    SavedSelection {", "    UnknownEffect { owner: AssetId },\n    SavedSelection {")
        self.assertTrue(self.errors())

    def test_34_required_option_body_is_not_a_defaulting_escape(self):
        original = "Option::<T>::deserialize(deserializer)"
        for replacement in ["Ok(None)", "Option::<T>::deserialize(deserializer).or(Ok(None))"]:
            with self.subTest(body=replacement):
                self.replace(SCHEMA, original, replacement)
                self.assertTrue(self.errors())
        self.replace(SCHEMA, original, "Option::<T> :: deserialize (deserializer)")
        self.assertEqual(self.errors(), [])

    def test_35_allocation_byte_order_domain_and_uuid_bits_are_pinned(self):
        mutations = [
            ('b"cell.project.domain-full-allocation.v1\\0"', 'b"cell.project.other-allocation.v1\\0"'),
            ("input.extend_from_slice(project.as_raw().as_bytes());", ""),
            ("input.extend_from_slice(request.command_id.as_raw().as_bytes());", "input.extend_from_slice(owner.as_raw().as_bytes());"),
            ("input.extend_from_slice(binding.as_bytes());", "input.extend_from_slice(binding.as_bytes()); input.extend_from_slice(binding.as_bytes());"),
            ("input.extend_from_slice(before.as_raw().as_bytes());", ""),
            ("raw.copy_from_slice(&digest.as_bytes()[..16]);", "raw.copy_from_slice(&digest.as_bytes()[16..]);"),
            ("raw[6] = (raw[6] & 0x0f) | 0x80;", "raw[6] = (raw[6] & 0x0f) | 0x50;"),
            ("raw[8] = (raw[8] & 0x3f) | 0x80;", "raw[8] = 0;"),
        ]
        for old, new in mutations:
            with self.subTest(change=old):
                self.replace(PARENT, old, new)
                self.assertTrue(self.errors())
        self.replace(PARENT, "input.extend_from_slice(binding.as_bytes());", "input . extend_from_slice (binding . as_bytes ());")
        self.assertEqual(self.errors(), [])
