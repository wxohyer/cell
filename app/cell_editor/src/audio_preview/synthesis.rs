pub(crate) const SAMPLE_RATE: u32 = 48_000;

pub(crate) fn wav(
    channels: u16,
    seconds: f64,
    mut sample: impl FnMut(usize, u16) -> f64,
) -> Vec<u8> {
    let frames = (seconds * SAMPLE_RATE as f64) as usize;
    let data_bytes = (frames * channels as usize * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_bytes as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * channels as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    for frame in 0..frames {
        for channel in 0..channels {
            let value = (sample(frame, channel).clamp(-1., 1.) * i16::MAX as f64).round() as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// A sharp discharge and two weaker restrikes with a short sizzling tail.
pub(crate) fn arc_wav() -> Vec<u8> {
    let mut seed = 0x502af941_u32;
    let mut previous = 0.;
    wav(1, 0.19, |frame, _| {
        let t = frame as f64 / SAMPLE_RATE as f64;
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = f64::from(seed) / f64::from(u32::MAX) * 2. - 1.;
        let hiss = noise - 0.65 * previous;
        previous = noise;
        let mut envelope = 0.;
        for (start, gain) in [(0., 1.), (0.023, 0.66), (0.071, 0.4)] {
            let age = t - start;
            if age >= 0. {
                envelope += gain * ((-180. * age).exp() + 0.22 * (-34. * age).exp());
            }
        }
        let whine = (std::f64::consts::TAU * t * (3100. - 6700. * t)).sin();
        envelope * (0.51 * hiss + 0.14 * whine) * ((0.19 - t) / 0.01).min(1.)
    })
}
