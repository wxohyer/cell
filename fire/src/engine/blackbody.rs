use std::sync::OnceLock;

pub const BLACKBODY_TABLE_SIZE: usize = 512;

// Wyman、Sloan 和 Shirley 的 CIE 1931 观测者拟合（式 4、表 1）。
const LOBES: [&[[f64; 4]]; 3] = [
    &[
        [0.362, 442.0, 0.0624, 0.0374],
        [1.056, 599.8, 0.0264, 0.0323],
        [-0.065, 501.1, 0.049, 0.0382],
    ],
    &[
        [0.821, 568.8, 0.0213, 0.0247],
        [0.286, 530.9, 0.0613, 0.0322],
    ],
    &[
        [1.217, 437.0, 0.0845, 0.0278],
        [0.681, 459.0, 0.0385, 0.0725],
    ],
];

fn linear_rgb(kelvin: f64, observer: &[[f64; 3]; 95]) -> [f64; 3] {
    const H: f64 = 6.626_070_15e-34;
    const C: f64 = 299_792_458.0;
    const K: f64 = 1.380_649e-23;
    let mut xyz = [0.0; 3];
    for (index, response) in observer.iter().enumerate() {
        let wavelength = (360.0 + index as f64 * 5.0) * 1e-9;
        let radiance =
            (2.0 * H * C * C) / (wavelength.powi(5) * (H * C / (wavelength * K * kelvin)).exp_m1());
        for (value, weight) in xyz.iter_mut().zip(response) {
            *value += weight * radiance * 5e-9;
        }
    }
    let [x, y, z] = xyz;
    [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.204 * y + 1.057 * z,
    ]
    .map(|value| value.max(0.0))
}

/// RGB 按峰值归一化，第四个分量记录相对于 1800 K 的对数辐亮度。
pub fn blackbody_table() -> &'static [[f32; 4]; BLACKBODY_TABLE_SIZE] {
    static TABLE: OnceLock<[[f32; 4]; BLACKBODY_TABLE_SIZE]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let observer = std::array::from_fn(|index| {
            let wavelength = 360.0 + index as f64 * 5.0;
            LOBES.map(|lobes| {
                lobes
                    .iter()
                    .map(|&[height, center, left, right]| {
                        let width = if wavelength < center { left } else { right };
                        let distance = (wavelength - center) * width;
                        height * (-0.5 * distance * distance).exp()
                    })
                    .sum()
            })
        });
        let reference = linear_rgb(1800.0, &observer)
            .into_iter()
            .fold(0.0, f64::max);
        std::array::from_fn(|index| {
            let kelvin = 500.0 + 9500.0 * index as f64 / (BLACKBODY_TABLE_SIZE - 1) as f64;
            let rgb = linear_rgb(kelvin, &observer);
            let peak = rgb.into_iter().fold(0.0, f64::max);
            if peak <= 0.0 {
                return [0.0, 0.0, 0.0, -32.0];
            }
            let [r, g, b] = rgb.map(|value| (value / peak) as f32);
            [r, g, b, (peak / reference).log2().max(-32.0) as f32]
        })
    })
}
