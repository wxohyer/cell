use kira::{Frame, sound::static_sound::StaticSoundData};
use std::{io::Cursor, sync::Arc};
use symphonia::core::{
    audio::{
        Audio, AudioBuffer, GenericAudioBufferRef,
        conv::{FromSample, IntoSample},
        sample::Sample,
    },
    codecs::CodecParameters,
    formats::TrackType,
    io::MediaSourceStream,
};

pub(crate) const MAX_CLIP_BYTES: usize = 128 * 1024 * 1024;
const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_PACKETS: usize = 1_000_000;
const MAX_PACKET_BYTES: usize = 4 * 1024 * 1024;
const MAX_PACKET_FRAMES: usize = 262_144;

#[derive(Clone, Debug, PartialEq)]
pub struct ClipMetadata {
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_seconds: f64,
    /// All retained decoded PCM, including the shared 3D mono conversion.
    pub decoded_bytes: usize,
}

#[derive(Debug)]
pub struct AudioClip {
    pub metadata: ClipMetadata,
    pub(crate) stereo: StaticSoundData,
    pub(crate) mono: StaticSoundData,
}
impl AudioClip {
    pub(crate) fn retained_bytes(&self) -> usize {
        let mono = if Arc::ptr_eq(&self.stereo.frames, &self.mono.frames) {
            0
        } else {
            self.mono.frames.len()
        };
        (self.stereo.frames.len() + mono) * std::mem::size_of::<Frame>()
    }
}

/// Decodes authorized bytes. No path, network, device, or author document access.
pub fn decode_clip(bytes: Arc<[u8]>) -> Result<Arc<AudioClip>, String> {
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
        return Err("audio encoded-byte budget exceeded (64 MiB)".into());
    }
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut reader = symphonia::default::get_probe()
        .probe(
            &Default::default(),
            stream,
            Default::default(),
            Default::default(),
        )
        .map_err(|e| format!("audio probe: {e}"))?;
    let track = reader
        .default_track(TrackType::Audio)
        .ok_or("audio track missing")?;
    let track_id = track.id;
    let params = match track.codec_params.as_ref() {
        Some(CodecParameters::Audio(params)) => params.clone(),
        _ => return Err("audio codec parameters missing".into()),
    };
    let sample_rate = params.sample_rate.ok_or("audio sample rate missing")?;
    if !(8_000..=192_000).contains(&sample_rate) {
        return Err("audio sample rate must be 8000..192000 Hz".into());
    }
    if params
        .channels
        .as_ref()
        .is_some_and(|c| !matches!(c.count(), 1 | 2))
    {
        return Err("audio supports mono or stereo only".into());
    }
    if params
        .max_frames_per_packet
        .is_some_and(|n| n > MAX_PACKET_FRAMES as u64)
        || params
            .extra_data
            .as_ref()
            .is_some_and(|d| d.len() > MAX_PACKET_BYTES)
    {
        return Err("audio decoder initialization budget exceeded".into());
    }
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &Default::default())
        .map_err(|e| format!("audio decoder: {e}"))?;
    let mut frames: Vec<Frame> = Vec::new();
    let mut channels = None;
    let mut ended = false;
    for _ in 0..MAX_PACKETS {
        let Some(packet) = reader
            .next_packet()
            .map_err(|e| format!("audio packet: {e}"))?
        else {
            ended = true;
            break;
        };
        if packet.data.len() > MAX_PACKET_BYTES {
            return Err("audio packet byte budget exceeded".into());
        }
        if packet.track_id != track_id {
            continue;
        }
        let buffer = decoder
            .decode(&packet)
            .map_err(|e| format!("audio decode: {e}"))?;
        let planes = buffer.num_planes();
        if !matches!(planes, 1 | 2) {
            return Err("audio supports mono or stereo only".into());
        }
        if buffer.spec().rate() != sample_rate || channels.is_some_and(|c| c != planes) {
            return Err("changing audio sample rate or channel layout is unsupported".into());
        }
        channels = Some(planes);
        let copies = if planes == 2 { 2 } else { 1 };
        let limit = MAX_CLIP_BYTES / (std::mem::size_of::<Frame>() * copies);
        if buffer.frames() > MAX_PACKET_FRAMES
            || frames
                .len()
                .checked_add(buffer.frames())
                .is_none_or(|n| n > limit)
        {
            return Err("audio decoded PCM budget exceeded (128 MiB)".into());
        }
        match &buffer {
            GenericAudioBufferRef::U8(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::U16(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::U24(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::U32(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::S8(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::S16(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::S24(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::S32(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::F32(b) => append(&mut frames, b)?,
            GenericAudioBufferRef::F64(b) => append(&mut frames, b)?,
        }
    }
    if !ended {
        return Err("audio packet count budget exceeded".into());
    }
    if frames.is_empty() {
        return Err("audio clip contains no samples".into());
    }
    let channels = channels.ok_or("audio channels missing")? as u16;
    let duration_seconds = frames.len() as f64 / f64::from(sample_rate);
    let decoded_bytes =
        frames.len() * std::mem::size_of::<Frame>() * if channels == 2 { 2 } else { 1 };
    let stereo = StaticSoundData {
        sample_rate,
        frames: frames.into(),
        settings: Default::default(),
        slice: None,
    };
    let mono = if channels == 2 {
        let mut mono = Vec::new();
        mono.try_reserve_exact(stereo.frames.len())
            .map_err(|_| "audio mono allocation failed")?;
        mono.extend(
            stereo
                .frames
                .iter()
                .map(|f| Frame::from_mono((f.left + f.right) * 0.5)),
        );
        StaticSoundData {
            frames: mono.into(),
            ..stereo.clone()
        }
    } else {
        stereo.clone()
    };
    Ok(Arc::new(AudioClip {
        metadata: ClipMetadata {
            sample_rate,
            channels,
            duration_seconds,
            decoded_bytes,
        },
        stereo,
        mono,
    }))
}

fn append<S: Sample>(frames: &mut Vec<Frame>, buffer: &AudioBuffer<S>) -> Result<(), String>
where
    f32: FromSample<S>,
{
    let left = buffer.plane(0).ok_or("audio left channel missing")?;
    let right = if buffer.num_planes() == 2 {
        buffer.plane(1).ok_or("audio right channel missing")?
    } else {
        left
    };
    if left.len() != right.len() {
        return Err("audio channel lengths differ".into());
    }
    frames
        .try_reserve_exact(left.len())
        .map_err(|_| "audio PCM allocation failed")?;
    for (&left, &right) in left.iter().zip(right) {
        let left: f32 = left.into_sample();
        let right: f32 = right.into_sample();
        if !left.is_finite() || !right.is_finite() {
            return Err("audio contains non-finite PCM".into());
        }
        frames.push(Frame::new(left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0)));
    }
    Ok(())
}
