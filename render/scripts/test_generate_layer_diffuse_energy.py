"""Cheap regression: joint integration must consume GPU f32 coefficient values."""
import importlib.util
from pathlib import Path
import struct
import unittest
from unittest.mock import patch
spec = importlib.util.spec_from_file_location('joint_energy', Path(__file__).with_name('generate-layer-diffuse-energy.py'))
joint = importlib.util.module_from_spec(spec)
spec.loader.exec_module(joint)

class SourceCoefficientTests(unittest.TestCase):
    def test_short_rust_literals_round_to_f32_before_joint_integration(self):
        text_values = [0.999999, 0.04, 0.12345679, 0.0000013211816]
        with patch.object(joint.formatter, 'read_existing_table', return_value=[text_values]):
            actual = joint.read_f32_table(Path('unused'))[0]
        expected = struct.unpack('<4f', struct.pack('<4f', *text_values))
        self.assertEqual(actual, expected)
        self.assertNotEqual(actual[0], text_values[0])
        # The near-one loss must be formed from the actual node, not its text.
        self.assertEqual(1. - actual[0], 1. - expected[0])
        self.assertNotEqual(1. - actual[0], 1. - text_values[0])

if __name__ == '__main__':
    unittest.main()
