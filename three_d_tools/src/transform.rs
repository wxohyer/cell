use cell_3d::asset::Transform;
use serde_json::Value;

use crate::{ImportError, ImportResult, invalid};

/// Relative tolerance per matrix basis column; allows f32 exporter rounding
/// while still rejecting genuine shear. Translation is copied without arithmetic.
const MATRIX_TOLERANCE: f64 = 1.0e-5;

/// Read the original JSON numbers instead of the glTF library's f32 transform view.
pub(crate) fn node_transform(raw: &Value) -> ImportResult<Transform> {
    let object = raw
        .as_object()
        .ok_or_else(|| invalid("node must be an object"))?;
    let transform = if let Some(matrix) = object.get("matrix") {
        if ["translation", "rotation", "scale"]
            .iter()
            .any(|key| object.contains_key(*key))
        {
            return Err(invalid("node cannot contain both matrix and TRS"));
        }
        decompose(array(matrix, "node matrix")?)?
    } else {
        let mut transform = Transform::default();
        if let Some(value) = object.get("translation") {
            transform.translation = array(value, "node translation")?;
        }
        if let Some(value) = object.get("rotation") {
            transform.rotation = array(value, "node rotation")?;
        }
        if let Some(value) = object.get("scale") {
            transform.scale = array(value, "node scale")?;
        }
        transform
    };
    transform.validate()?;
    Ok(transform)
}

fn array<const N: usize>(raw: &Value, field: &str) -> ImportResult<[f64; N]> {
    let values = raw
        .as_array()
        .filter(|values| values.len() == N)
        .ok_or_else(|| invalid(format!("{field} must contain {N} numbers")))?;
    let mut result = [0.; N];
    for (output, input) in result.iter_mut().zip(values) {
        *output = input
            .as_f64()
            .filter(|value| value.is_finite())
            .ok_or_else(|| invalid(format!("{field} must contain finite numbers")))?;
    }
    Ok(result)
}

fn decompose(matrix: [f64; 16]) -> ImportResult<Transform> {
    // glTF stores column-major matrices acting on column vectors: T * R * S.
    // Even a tiny projective term can substantially change points with large
    // coordinates. Only the linear TRS decomposition has a numerical tolerance.
    if matrix[3] != 0. || matrix[7] != 0. || matrix[11] != 0. || matrix[15] != 1. {
        return Err(invalid("node matrix must be affine"));
    }
    let mut columns = [
        [matrix[0], matrix[1], matrix[2]],
        [matrix[4], matrix[5], matrix[6]],
        [matrix[8], matrix[9], matrix[10]],
    ];
    // hypot avoids overflow/underflow from squaring otherwise representable scales.
    let mut scale = columns.map(|column| column[0].hypot(column[1]).hypot(column[2]));
    if scale.iter().any(|value| !value.is_finite() || *value == 0.) {
        return Err(invalid("node matrix has zero or unrepresentable scale"));
    }
    for (column, magnitude) in columns.iter_mut().zip(scale) {
        for value in column {
            *value /= magnitude;
        }
    }
    if dot(columns[0], columns[1]).abs() > MATRIX_TOLERANCE
        || dot(columns[0], columns[2]).abs() > MATRIX_TOLERANCE
        || dot(columns[1], columns[2]).abs() > MATRIX_TOLERANCE
    {
        return Err(ImportError::Unsupported(
            "node matrix contains shear; static TRS cannot preserve it".into(),
        ));
    }
    // Signed scale decompositions are not unique. Assign reflection to X consistently;
    // two negative source axes can instead be represented by a proper rotation.
    if dot(columns[0], cross(columns[1], columns[2])) < 0. {
        scale[0] = -scale[0];
        for value in &mut columns[0] {
            *value = -*value;
        }
    }
    let rotation = quaternion(columns);
    let transform = Transform {
        translation: [matrix[12], matrix[13], matrix[14]],
        rotation,
        scale,
    };
    transform.validate()?;

    // Validate the actual reconstructed values, per column rather than against a
    // global maximum that could let a large translation/scale conceal shear.
    let rebuilt = rotation_columns(rotation);
    for column in 0..3 {
        for row in 0..3 {
            let actual = rebuilt[column][row] * scale[column];
            let expected = matrix[column * 4 + row];
            let magnitude = scale[column].abs();
            if !actual.is_finite()
                || (actual / magnitude - expected / magnitude).abs() > MATRIX_TOLERANCE
            {
                return Err(ImportError::Unsupported(
                    "node matrix cannot be preserved as TRS within tolerance".into(),
                ));
            }
        }
    }
    Ok(transform)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn quaternion(columns: [[f64; 3]; 3]) -> [f64; 4] {
    let [[r00, r10, r20], [r01, r11, r21], [r02, r12, r22]] = columns;
    let trace = r00 + r11 + r22;
    // Select the largest quaternion component to avoid cancellation near a half-turn.
    let mut result = if trace > 0. {
        let s = (trace + 1.).sqrt() * 2.;
        [(r21 - r12) / s, (r02 - r20) / s, (r10 - r01) / s, s / 4.]
    } else if r00 >= r11 && r00 >= r22 {
        let s = (1. + r00 - r11 - r22).sqrt() * 2.;
        [s / 4., (r01 + r10) / s, (r02 + r20) / s, (r21 - r12) / s]
    } else if r11 >= r22 {
        let s = (1. + r11 - r00 - r22).sqrt() * 2.;
        [(r01 + r10) / s, s / 4., (r12 + r21) / s, (r02 - r20) / s]
    } else {
        let s = (1. + r22 - r00 - r11).sqrt() * 2.;
        [(r02 + r20) / s, (r12 + r21) / s, s / 4., (r10 - r01) / s]
    };
    let length = result[0].hypot(result[1]).hypot(result[2]).hypot(result[3]);
    for value in &mut result {
        *value /= length;
    }
    result
}

fn rotation_columns([x, y, z, w]: [f64; 4]) -> [[f64; 3]; 3] {
    [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y + z * w),
            2. * (x * z - y * w),
        ],
        [
            2. * (x * y - z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z + x * w),
        ],
        [
            2. * (x * z + y * w),
            2. * (y * z - x * w),
            1. - 2. * (x * x + y * y),
        ],
    ]
}

/// Produce a readable display name accepted by the canonical resource format.
pub(crate) fn name(raw: Option<&str>, fallback: &str) -> String {
    fn clean(raw: &str) -> String {
        let mut result = String::with_capacity(256.min(raw.len()));
        for character in raw.trim().chars() {
            let character = if character.is_control() {
                ' '
            } else {
                character
            };
            if result.is_empty() && character.is_whitespace() {
                continue;
            }
            if result.len() + character.len_utf8() > 256 {
                break;
            }
            result.push(character);
        }
        result.truncate(result.trim_end().len());
        result
    }
    let cleaned = raw.map(clean).unwrap_or_default();
    if !cleaned.is_empty() {
        return cleaned;
    }
    let fallback = clean(fallback);
    if fallback.is_empty() {
        "Unnamed".into()
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn from_matrix(matrix: [f64; 16]) -> ImportResult<Transform> {
        node_transform(&json!({ "matrix": matrix }))
    }

    #[test]
    fn trs_retains_original_f64_components() {
        let raw = json!({
            "translation": [16_777_217.125, -1_000_000_000_000.25, 1.0e-100],
            "rotation": [0.6, 0., 0., 0.8],
            "scale": [1.000_000_000_000_000_2, -2.000_000_000_000_000_4, 1.0e-200]
        });
        let transform = node_transform(&raw).unwrap();
        assert_eq!(
            transform.translation,
            [16_777_217.125, -1_000_000_000_000.25, 1.0e-100]
        );
        assert_eq!(transform.rotation, [0.6, 0., 0., 0.8]);
        assert_eq!(
            transform.scale,
            [1.000_000_000_000_000_2, -2.000_000_000_000_000_4, 1.0e-200]
        );
    }

    #[test]
    fn absent_trs_uses_identity_but_malformed_values_are_rejected() {
        assert_eq!(node_transform(&json!({})).unwrap(), Transform::default());
        assert_eq!(
            node_transform(&json!({ "scale": [1, 0, 1] }))
                .unwrap()
                .scale,
            [1., 0., 1.]
        );
        for raw in [
            json!(null),
            json!({ "translation": null }),
            json!({ "translation": [0, 0] }),
            json!({ "scale": [1, "1", 1] }),
            json!({ "rotation": [0, 0, 0, 2] }),
            json!({ "matrix": [1, 2] }),
            json!({ "matrix": vec![0; 16] }),
        ] {
            assert!(node_transform(&raw).is_err(), "accepted {raw}");
        }
    }

    #[test]
    fn matrix_and_any_explicit_trs_field_are_mutually_exclusive() {
        for field in ["translation", "rotation", "scale"] {
            let mut raw = json!({ "matrix": [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.] });
            raw[field] = Value::Null;
            assert!(node_transform(&raw).is_err());
        }
    }

    #[test]
    fn column_major_rotation_and_nonuniform_scale_are_preserved() {
        // +90 degrees around Z, with scale [2, 3, 4] and non-f32 translation.
        let transform = from_matrix([
            0.,
            2.,
            0.,
            0.,
            -3.,
            0.,
            0.,
            0.,
            0.,
            0.,
            4.,
            0.,
            16_777_217.125,
            20.,
            -30.,
            1.,
        ])
        .unwrap();
        assert_eq!(transform.translation, [16_777_217.125, 20., -30.]);
        assert_eq!(transform.scale, [2., 3., 4.]);
        let [x, y, z, w] = transform.rotation;
        assert!(x.abs() < 1e-15 && y.abs() < 1e-15);
        assert!((z - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15);
        assert!((w - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15);
    }

    #[test]
    fn oblique_half_turn_with_negative_scale_preserves_rotation() {
        // 180 degrees around [0.6, 0.8, 0], followed by scale [-2, 3, 4].
        let transform = from_matrix([
            0.56, -1.92, 0., 0., 2.88, 0.84, 0., 0., 0., 0., -4., 0., 0., 0., 0., 1.,
        ])
        .unwrap();
        for (actual, expected) in transform.scale.into_iter().zip([-2., 3., 4.]) {
            assert!((actual - expected).abs() < 1e-14);
        }
        let expected = [0.6, 0.8, 0., 0.];
        let alignment = transform
            .rotation
            .into_iter()
            .zip(expected)
            .map(|(actual, expected)| actual * expected)
            .sum::<f64>();
        assert!((alignment.abs() - 1.).abs() < 1e-14);
    }

    #[test]
    fn half_turns_and_all_scale_sign_combinations_reconstruct() {
        // The exact diagonal result exercises every quaternion half-turn branch.
        for sx in [-2., 2.] {
            for sy in [-3., 3.] {
                for sz in [-4., 4.] {
                    let transform = from_matrix([
                        sx, 0., 0., 0., 0., sy, 0., 0., 0., 0., sz, 0., 5., 6., 7., 1.,
                    ])
                    .unwrap();
                    transform.validate().unwrap();
                    assert_eq!(transform.translation, [5., 6., 7.]);
                    assert_eq!(transform.scale[0].is_sign_negative(), sx * sy * sz < 0.);
                    assert_eq!(transform.scale[1..], [3., 4.]);
                    let basis = rotation_columns(transform.rotation);
                    for (column, expected) in [sx, sy, sz].into_iter().enumerate() {
                        for (row, &value) in basis[column].iter().enumerate() {
                            assert!(
                                (value * transform.scale[column]
                                    - if column == row { expected } else { 0. })
                                .abs()
                                    < 1e-12
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn extreme_finite_scales_do_not_overflow_or_underflow_the_norm() {
        let transform = from_matrix([
            1e200, 0., 0., 0., 0., 1e-200, 0., 0., 0., 0., -1e100, 0., 0., 0., 0., 1.,
        ])
        .unwrap();
        assert_eq!(transform.scale, [-1e200, 1e-200, 1e100]);
    }

    #[test]
    fn f32_precision_orthonormal_matrix_decomposes_without_false_shear() {
        // Real-world glTF exporters commonly serialize orthonormal matrices from f32,
        // introducing ~1e-8..1e-6 column dot-product noise without any real shear.
        let transform = from_matrix([
            0.9999731298122772,
            2.4930389794687156e-10,
            0.007271141677653514,
            0.0,
            0.00028589165525974325,
            0.9992264402801116,
            -0.03931766161519466,
            0.0,
            -0.007265516433916368,
            0.03931874040150983,
            0.9992006109755949,
            0.0,
            -0.002960038775295769,
            0.19830312688243037,
            0.8281509934188604,
            1.0,
        ])
        .unwrap();
        transform.validate().unwrap();
        assert_eq!(
            transform.translation,
            [
                -0.002960038775295769,
                0.19830312688243037,
                0.8281509934188604
            ]
        );
        for component in transform.scale {
            assert!((component - 1.0).abs() < 1.0e-5);
        }
    }

    #[test]
    fn shear_cannot_hide_behind_a_large_translation_or_another_scale() {
        let result = from_matrix([
            1e100, 0., 0., 0., 1e-10, 1e-10, 0., 0., 0., 0., 1., 0., 1e200, 0., 0., 1.,
        ]);
        assert!(
            matches!(result, Err(ImportError::Unsupported(message)) if message.contains("shear"))
        );
    }

    #[test]
    fn perspective_and_zero_scale_are_rejected() {
        for matrix in [
            [
                1., 0., 0., 1e-12, 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
            ],
            [
                1., 0., 0., 0.01, 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
            ],
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 2.,
            ],
            [
                1., 0., 0., 0., 0., 0., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
            ],
        ] {
            assert!(from_matrix(matrix).is_err());
        }
    }

    #[test]
    fn names_clean_controls_and_apply_a_nonempty_bounded_fallback() {
        assert_eq!(name(Some("  模型\nLeft\0 arm  "), "node"), "模型 Left  arm");
        assert_eq!(name(Some("\n\t\0 "), "node-7"), "node-7");
        assert_eq!(name(None, "\0"), "Unnamed");
        let raw = format!("{}模型", "a".repeat(254));
        assert_eq!(name(Some(&raw), "node"), "a".repeat(254));
        let unicode = name(Some(&"模型".repeat(100)), "node");
        assert_eq!(unicode.len(), 255);
        assert!(!unicode.chars().any(char::is_control));
        assert_eq!(name(None, &"a".repeat(300)).len(), 256);
    }
}
