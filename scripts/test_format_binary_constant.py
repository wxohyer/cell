"""The IPC constant is u16; existing JSON envelopes still require u32."""
import unittest
import check_format_baseline as checker


class BinaryConstantTests(unittest.TestCase):
    def test_actual_ipc_constant_and_strict_default_width_and_version(self):
        source = (checker.ROOT / "blueprint_function_wasm/src/process_protocol.rs").read_text()
        self.assertTrue(checker.constant_version_matches(source, "VERSION", 1, "u16"))
        self.assertFalse(checker.constant_version_matches(source, "VERSION", 1))
        self.assertFalse(checker.constant_version_matches(source, "VERSION", 2, "u16"))
        self.assertFalse(checker.constant_version_matches(source, "VERSION", 1, "u8"))
        existing = (checker.ROOT / "app/cell_editor/src/run_release.rs").read_text()
        self.assertTrue(checker.constant_version_matches(existing, "RELEASE_REPORT_VERSION", 1))
        self.assertFalse(checker.constant_version_matches(existing, "RELEASE_REPORT_VERSION", 1, "u16"))


if __name__ == "__main__":
    unittest.main()
