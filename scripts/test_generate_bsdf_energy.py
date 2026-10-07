"""Fast formatter regressions; importing the generator must never sample the BSDF."""
from decimal import Decimal, localcontext
from fractions import Fraction
import importlib.util
from pathlib import Path
import random
import struct
import sys
import unittest
from unittest import mock


ROOT = Path(__file__).resolve().parents[1]
GENERATOR = ROOT / 'render/scripts/generate-bsdf-energy.py'


def load_generator():
    spec = importlib.util.spec_from_file_location('generate_bsdf_energy', GENERATOR)
    module = importlib.util.module_from_spec(spec)
    # NumPy is deliberately unavailable: formatter checks must stay cheap in CI.
    with mock.patch.dict(sys.modules, {'numpy': None}):
        spec.loader.exec_module(module)
    return module


def exact_decimal(value):
    with localcontext() as context:
        context.prec = 250
        return str(Decimal(value.numerator) / Decimal(value.denominator))


def as_f32(bits):
    return struct.unpack('>f', struct.pack('>I', bits))[0]


def parsed_bits(literal):
    return struct.unpack('>I', struct.pack('>f', float(literal)))[0]


class BsdfEnergyFormatterTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.generator = load_generator()

    def test_import_does_not_require_numpy_or_start_sampling(self):
        module = load_generator()
        self.assertEqual((module.N, module.SAMPLES), (129, 65536))

    def test_common_values_and_finite_extremes_keep_their_f32_bits(self):
        bits = [
            0, 1, 2, 0x007fffff, 0x00800000, 0x00800001,
            0x3dcccccd, 0x3f000000, 0x3f7fffff, 0x3f800000,
            0x3f800001, 0x7f7fffff,
        ]
        for unsigned in bits:
            for sign in [0, 0x80000000]:
                expected = unsigned | sign
                with self.subTest(bits=f'{expected:08x}'):
                    literal = self.generator.format_f32(as_f32(expected))
                    self.assertEqual(parsed_bits(literal), expected)
        self.assertEqual(self.generator.format_f32(0.1), '0.1')
        self.assertEqual(self.generator.format_f32(1.0), '1.0')
        self.assertEqual(self.generator.format_f32(-0.0), '-0.0')

    def test_exact_halfway_rounding_is_even_and_avoids_f64_double_rounding(self):
        halfway = Fraction(1) + Fraction(1, 2**24)
        epsilon = Fraction(1, 10**30)
        below, above = exact_decimal(halfway - epsilon), exact_decimal(halfway + epsilon)
        self.assertEqual(float(below), float(above))
        self.assertEqual(self.generator._f32_bits(below), 0x3f800000)
        self.assertEqual(self.generator._f32_bits(above), 0x3f800001)
        self.assertEqual(self.generator._f32_bits(exact_decimal(halfway)), 0x3f800000)
        odd_halfway = Fraction(1) + Fraction(3, 2**24)
        self.assertEqual(self.generator._f32_bits(exact_decimal(odd_halfway)), 0x3f800002)
        self.assertEqual(self.generator._f32_bits('-' + above), 0xbf800001)

    def test_subnormal_and_normal_boundaries_round_to_even(self):
        half_subnormal = Fraction(1, 2**150)
        self.assertEqual(self.generator._f32_bits(exact_decimal(half_subnormal)), 0)
        self.assertEqual(self.generator._f32_bits(exact_decimal(3 * half_subnormal)), 2)
        above = half_subnormal + Fraction(1, 2**200)
        self.assertEqual(self.generator._f32_bits(exact_decimal(above)), 1)
        normal_boundary = Fraction(1, 2**126) - half_subnormal
        self.assertEqual(self.generator._f32_bits(exact_decimal(normal_boundary)), 0x00800000)

    def test_original_nine_decimal_quantization_precedes_f32_rounding(self):
        # Direct f64 -> f32 rounds this exact midpoint down to even. The original
        # .9e output is just above it, so Rust parsed the next f32 instead.
        value = 1.0 + 2**-24
        self.assertEqual(parsed_bits(str(value)), 0x3f800000)
        self.assertEqual(f'{value:.9e}', '1.000000060e+00')
        self.assertEqual(parsed_bits(self.generator.format_f32(value)), 0x3f800001)

    def test_deterministic_sample_of_finite_f32_values_roundtrips(self):
        random_bits = random.Random(66564)
        for _ in range(512):
            bits = random_bits.randrange(0x7f800000) | (random_bits.randrange(2) << 31)
            with self.subTest(bits=f'{bits:08x}'):
                self.assertEqual(parsed_bits(self.generator.format_f32(as_f32(bits))), bits)

    def test_committed_table_is_reproducible_without_resampling(self):
        target = self.generator.TARGET
        pixels = self.generator.read_existing_table(target)
        self.assertEqual(len(pixels), 129 * 129)
        self.assertTrue(all(len(pixel) == 4 for pixel in pixels))
        self.assertEqual(self.generator.emit_table(pixels), target.read_text())

    def test_invalid_shape_and_nonfinite_values_are_rejected(self):
        with self.assertRaises(ValueError):
            self.generator.emit_table([[0.0] * 4])
        for value in [float('nan'), float('inf'), float('-inf')]:
            with self.subTest(value=value), self.assertRaises(ValueError):
                self.generator.format_f32(value)


if __name__ == '__main__':
    unittest.main()
