use crate::{
    backend::{self, AudioBackend},
    config::{bounded, position_valid},
    *,
};
use kira::{
    AudioManager, AudioManagerSettings, Decibels, Tween,
    sound::{PlaybackState, static_sound::StaticSoundHandle},
    track::{TrackBuilder, TrackHandle},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

const MAX_SOURCES: usize = 256;
const MAX_VOICES: usize = 128;
const MAX_CACHE_BYTES: usize = 256 * 1024 * 1024;
const MAX_EVENTS: usize = 4096;
const MAX_RETIRED_OWNERS: usize = 4096;

struct Source {
    owner: OwnerKey,
    config: SourceConfig,
    clip: Arc<AudioClip>,
    position: [f64; 3],
    track: Rc<RefCell<TrackHandle>>,
    manual_paused: bool,
    autoplay_started: bool,
    autoplay_pending: bool,
    continuous_start_seconds: f64,
}
struct Voice {
    key: SourceKey,
    owner: OwnerKey,
    serial: u64,
    one_shot: bool,
    handle: StaticSoundHandle,
    ending: Option<EndReason>,
    // Keep old PCM and source track alive until its fade has really completed.
    clip: Arc<AudioClip>,
    _track: Rc<RefCell<TrackHandle>>,
    spatial: Option<(SourceConfig, [f64; 3])>,
}

/// Owns runtime projections only. Source/Owner identities are assigned by the host.
pub struct AudioEngine {
    manager: AudioManager<AudioBackend>,
    buses: [TrackHandle; 4],
    sources: BTreeMap<SourceKey, Source>,
    voices: Vec<Voice>,
    mounted: BTreeSet<OwnerKey>,
    retired: BTreeSet<OwnerKey>,
    retirement_exhausted: bool,
    events: VecDeque<PlaybackEvent>,
    listener: ListenerPose,
    listener_enabled: bool,
    run_paused: bool,
    next_serial: u64,
    failed: Option<String>,
    diagnostics: backend::DeviceDiagnostics,
}

impl AudioEngine {
    pub fn new() -> Result<Self, String> {
        let mut settings = AudioManagerSettings::<AudioBackend>::default();
        #[cfg(all(test, not(target_arch = "wasm32")))]
        {
            settings.backend_settings.sample_rate = 8_000;
            settings.internal_buffer_size = 16;
        }
        settings.capacities.sub_track_capacity = 4;
        settings.capacities.listener_capacity = 0;
        settings.capacities.clock_capacity = 0;
        settings.capacities.modulator_capacity = 0;
        settings.capacities.send_track_capacity = 0;
        let mut manager = AudioManager::new(settings).map_err(|e| format!("audio device: {e}"))?;
        let mut make_bus = || {
            manager
                .add_sub_track(
                    TrackBuilder::new()
                        .sound_capacity(0)
                        .sub_track_capacity(MAX_SOURCES + MAX_VOICES),
                )
                .map_err(|e| format!("audio bus: {e}"))
        };
        let buses = [make_bus()?, make_bus()?, make_bus()?, make_bus()?];
        Ok(Self {
            manager,
            buses,
            sources: BTreeMap::new(),
            voices: Vec::new(),
            mounted: BTreeSet::new(),
            retired: BTreeSet::new(),
            retirement_exhausted: false,
            events: VecDeque::new(),
            listener: ListenerPose::default(),
            listener_enabled: false,
            run_paused: false,
            next_serial: 1,
            failed: None,
            diagnostics: Default::default(),
        })
    }

    pub fn device_status(&mut self) -> DeviceStatus {
        let status = backend::status(self.manager.backend_mut(), &mut self.diagnostics);
        if let DeviceStatus::Failed(error) = &status {
            self.failed = Some(error.clone());
        }
        if let Some(error) = &self.failed {
            DeviceStatus::Failed(error.clone())
        } else {
            status
        }
    }

    /// Drains up to 64 retained warning messages plus one overflow summary.
    /// Polls CPAL first. Xruns do not stop playback or fault the run.
    pub fn take_warnings(&mut self) -> Vec<String> {
        let _ = self.device_status();
        self.diagnostics.take()
    }

    /// Web: invoke in the actual user-activation stack. No deferred voice queue.
    pub fn unlock(&mut self) -> Result<(), String> {
        backend::unlock(self.manager.backend_mut())?;
        // Browser resume is a real recovery request. Native unlock is a no-op
        // and cannot establish that a disconnected/invalidated stream recovered.
        #[cfg(target_arch = "wasm32")]
        {
            self.failed = None;
        }
        Ok(())
    }

    pub fn install_source(
        &mut self,
        key: SourceKey,
        owner: OwnerKey,
        config: SourceConfig,
        clip: Arc<AudioClip>,
        position: [f64; 3],
    ) -> Result<(), String> {
        config.validate()?;
        position_valid(position)?;
        if self.retirement_exhausted || self.retired.contains(&owner) {
            return Err("audio owner has retired; use a fresh engine/owner".into());
        }
        if key.0 == 0 || owner.0 == 0 {
            return Err("audio keys must be nonzero".into());
        }
        if !self.sources.contains_key(&key) && self.sources.len() >= MAX_SOURCES {
            return Err("audio source budget exceeded (256)".into());
        }
        if self.sources.get(&key).is_some_and(|s| s.owner != owner) {
            return Err("audio source key belongs to another owner".into());
        }
        let mut clips = BTreeMap::new();
        for (other, source) in &self.sources {
            if *other != key {
                clips.insert(
                    Arc::as_ptr(&source.clip) as usize,
                    source.clip.retained_bytes(),
                );
            }
        }
        for voice in &self.voices {
            clips.insert(
                Arc::as_ptr(&voice.clip) as usize,
                voice.clip.retained_bytes(),
            );
        }
        clips.insert(Arc::as_ptr(&clip) as usize, clip.retained_bytes());
        if clips.values().sum::<usize>() > MAX_CACHE_BYTES {
            return Err("audio retained PCM budget exceeded (256 MiB)".into());
        }
        let (attenuation, _) = spatial(&config, position, self.listener, self.listener_enabled);
        let track = self.buses[config.bus.index()]
            .add_sub_track(
                TrackBuilder::new()
                    .sound_capacity(MAX_VOICES)
                    .sub_track_capacity(0)
                    .volume(db(attenuation)),
            )
            .map_err(|e| format!("audio source track: {e}"))?;
        if let Some(previous) = self.sources.get(&key) {
            let fade_out = previous.config.fade_out_seconds;
            self.end_voices(key, EndReason::Replaced, fade_out);
        }
        self.sources.insert(
            key,
            Source {
                owner,
                config,
                clip,
                position,
                track: Rc::new(RefCell::new(track)),
                manual_paused: false,
                autoplay_started: false,
                autoplay_pending: false,
                continuous_start_seconds: 0.0,
            },
        );
        // Installation never starts audio, including an already-mounted owner.
        Ok(())
    }

    pub fn mount_owner(&mut self, owner: OwnerKey) -> Result<(), String> {
        if self.retired.contains(&owner) || !self.sources.values().any(|s| s.owner == owner) {
            return Err("audio owner is missing or retired".into());
        }
        self.mounted.insert(owner);
        for source in self.sources.values_mut().filter(|s| s.owner == owner) {
            source.autoplay_pending = true;
        }
        self.start_autoplay(owner)
    }

    fn start_autoplay(&mut self, owner: OwnerKey) -> Result<(), String> {
        let keys: Vec<_> = self
            .sources
            .iter()
            .filter(|(_, s)| {
                s.owner == owner
                    && s.config.enabled
                    && s.config.autoplay
                    && s.autoplay_pending
                    && !s.autoplay_started
            })
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            match self.play(key, false) {
                Ok(_) => {
                    if let Some(source) = self.sources.get_mut(&key) {
                        source.autoplay_started = true;
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub fn play(&mut self, key: SourceKey, one_shot: bool) -> Result<u64, String> {
        self.collect_finished();
        match self.device_status() {
            DeviceStatus::Running => {}
            DeviceStatus::Locked => {
                return Err("audio device is locked; activate audio before playback".into());
            }
            DeviceStatus::Failed(error) => return Err(error),
        }
        if self.run_paused {
            return Err("audio run is paused".into());
        }
        let source = self.sources.get(&key).ok_or("audio source missing")?;
        if !source.config.enabled {
            return Err("audio source disabled".into());
        }
        if one_shot && source.manual_paused {
            return Err("audio source is paused; one-shots are not queued".into());
        }
        if !self.mounted.contains(&source.owner) {
            return Err("audio owner is not mounted".into());
        }
        if !one_shot
            && let Some(voice) = self
                .voices
                .iter()
                .find(|v| v.key == key && !v.one_shot && v.ending.is_none())
        {
            return Ok(voice.serial);
        }
        if self.voices.len() >= MAX_VOICES || self.events.len() + self.voices.len() + 1 > MAX_EVENTS
        {
            return Err("audio voice or undelivered-event budget exceeded".into());
        }
        // Fading tails are physical voices and remain charged to these budgets.
        if self.voices.iter().filter(|v| v.key == key).count() >= 32 {
            return Err("audio source physical voice budget exceeded (32)".into());
        }
        let config = source.config.clone();
        let owner = source.owner;
        let clip = source.clip.clone();
        let track = source.track.clone();
        let manually_paused = source.manual_paused;
        let (_, panning) = spatial(
            &config,
            source.position,
            self.listener,
            self.listener_enabled,
        );
        let voice_position = source.position;
        let active = self
            .voices
            .iter()
            .filter(|v| v.key == key && v.ending.is_none())
            .count();
        if active >= usize::from(config.max_voices) && config.overflow == AudioOverflow::PreventNew
        {
            return Err("audio source concurrency limit reached".into());
        }
        if self.next_serial > i64::MAX as u64 {
            return Err("audio event serial exhausted (signed 64-bit)".into());
        }
        let next = self
            .next_serial
            .checked_add(1)
            .ok_or("audio event serial exhausted")?;
        let data = if config.spatial_mode == AudioSpatialMode::ThreeD {
            &clip.mono
        } else {
            &clip.stereo
        };
        let data = data
            .start_position(if one_shot {
                0.0
            } else {
                source.continuous_start_seconds
            })
            .volume(db(config.volume))
            .playback_rate(config.pitch)
            .panning(panning as f32)
            .loop_region(if config.looping && !one_shot {
                Some(kira::sound::Region::from(0.0..))
            } else {
                None
            })
            .fade_in_tween(Some(tween(config.fade_in_seconds)));
        let mut handle = track
            .borrow_mut()
            .play(data)
            .map_err(|e| format!("audio play: {e:?}"))?;
        if manually_paused {
            handle.pause(tween(0.0));
        }
        if active >= usize::from(config.max_voices)
            && let Some(oldest) = self
                .voices
                .iter_mut()
                .find(|v| v.key == key && v.ending.is_none())
        {
            oldest.handle.stop(tween(config.fade_out_seconds));
            oldest.ending = Some(EndReason::Stolen);
        }
        let serial = self.next_serial;
        self.next_serial = next;
        self.voices.push(Voice {
            key,
            owner,
            serial,
            one_shot,
            handle,
            ending: None,
            clip,
            _track: track,
            spatial: (config.spatial_mode == AudioSpatialMode::ThreeD)
                .then_some((config, voice_position)),
        });
        Ok(serial)
    }

    pub fn pause(&mut self, key: SourceKey) -> Result<(), String> {
        self.sources
            .get_mut(&key)
            .ok_or("audio source missing")?
            .manual_paused = true;
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.key == key && v.ending.is_none())
        {
            v.handle.pause(tween(0.0));
        }
        Ok(())
    }
    pub fn resume(&mut self, key: SourceKey) -> Result<(), String> {
        self.sources
            .get_mut(&key)
            .ok_or("audio source missing")?
            .manual_paused = false;
        if !self.run_paused {
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.key == key && v.ending.is_none())
            {
                v.handle.resume(tween(0.0));
            }
        }
        Ok(())
    }
    pub fn stop(&mut self, key: SourceKey) -> Result<(), String> {
        let source = self.sources.get_mut(&key).ok_or("audio source missing")?;
        source.continuous_start_seconds = 0.0;
        let fade = source.config.fade_out_seconds;
        self.end_voices(key, EndReason::Stopped, fade);
        Ok(())
    }
    /// Positions only continuous playback. With no voice, remembers its next start.
    /// Does not play, resume, or change one-shots. The clip endpoint is allowed;
    /// a non-looping voice at the endpoint has no remaining samples.
    pub fn seek(&mut self, key: SourceKey, seconds: f64) -> Result<(), String> {
        let source = self.sources.get_mut(&key).ok_or("audio source missing")?;
        bounded(
            seconds,
            0.0,
            source.clip.stereo.num_frames() as f64 / f64::from(source.clip.stereo.sample_rate),
            "audio time",
        )?;
        source.continuous_start_seconds = seconds;
        for voice in self.voices.iter_mut().filter(|voice| {
            voice.key == key
                && !voice.one_shot
                && voice.ending.is_none()
                && voice.handle.state() != PlaybackState::Stopped
        }) {
            voice.handle.seek_to(seconds);
        }
        Ok(())
    }
    /// The last audio-thread observation; a playing seek appears after processing.
    /// A paused seek can retain the last emitted cursor until playback resumes.
    /// None means no live continuous voice, even when a next start is remembered.
    pub fn continuous_position(&self, key: SourceKey) -> Option<(f64, bool)> {
        let source = self.sources.get(&key)?;
        let voice = self.voices.iter().find(|voice| {
            voice.key == key
                && !voice.one_shot
                && voice.ending.is_none()
                && voice.handle.state() != PlaybackState::Stopped
        })?;
        Some((
            voice.handle.position(),
            !self.run_paused
                && !source.manual_paused
                && voice.handle.state() == PlaybackState::Playing,
        ))
    }
    fn end_voices(&mut self, key: SourceKey, reason: EndReason, fade: f64) {
        for voice in self
            .voices
            .iter_mut()
            .filter(|v| v.key == key && v.ending.is_none())
        {
            voice.handle.stop(tween(fade));
            voice.ending = Some(reason);
        }
    }
    pub fn set_volume(&mut self, key: SourceKey, volume: f64) -> Result<(), String> {
        self.fade(key, volume, 0.0)
    }
    pub fn fade(&mut self, key: SourceKey, volume: f64, seconds: f64) -> Result<(), String> {
        bounded(volume, 0.0, 1.0, "volume")?;
        bounded(seconds, 0.0, 60.0, "fade")?;
        self.sources
            .get_mut(&key)
            .ok_or("audio source missing")?
            .config
            .volume = volume;
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.key == key && v.ending.is_none())
        {
            v.handle.set_volume(db(volume), tween(seconds));
        }
        Ok(())
    }
    pub fn set_pitch(&mut self, key: SourceKey, pitch: f64) -> Result<(), String> {
        bounded(pitch, 0.125, 8.0, "pitch")?;
        self.sources
            .get_mut(&key)
            .ok_or("audio source missing")?
            .config
            .pitch = pitch;
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.key == key && v.ending.is_none())
        {
            v.handle.set_playback_rate(pitch, tween(0.0));
        }
        Ok(())
    }
    pub fn is_playing(&self, key: SourceKey) -> bool {
        !self.run_paused
            && !self.sources.get(&key).is_none_or(|s| s.manual_paused)
            && self.voices.iter().any(|v| {
                v.key == key && v.ending.is_none() && v.handle.state() == PlaybackState::Playing
            })
    }
    pub fn playback_position(&self, key: SourceKey) -> Option<f64> {
        self.voices
            .iter()
            .find(|v| v.key == key && v.ending.is_none())
            .map(|v| v.handle.position())
    }
    pub fn set_source_position(
        &mut self,
        key: SourceKey,
        position: [f64; 3],
    ) -> Result<(), String> {
        position_valid(position)?;
        self.sources
            .get_mut(&key)
            .ok_or("audio source missing")?
            .position = position;
        self.update_spatial(key);
        Ok(())
    }
    pub fn set_listener(&mut self, mut pose: ListenerPose) -> Result<(), String> {
        position_valid(pose.position)?;
        if !pose.right.iter().all(|v| v.is_finite()) {
            return Err("invalid audio listener right axis".into());
        }
        let length = pose.right.iter().map(|v| v * v).sum::<f64>().sqrt();
        if !length.is_finite() || length < 1.0e-12 {
            return Err("invalid audio listener right axis".into());
        }
        for axis in &mut pose.right {
            *axis /= length;
        }
        self.listener = pose;
        let keys: Vec<_> = self.sources.keys().copied().collect();
        for key in keys {
            self.update_spatial(key);
        }
        Ok(())
    }
    /// Disables only 3D gain. The pose and physical source positions are retained.
    /// Defaults to false; a host must explicitly enable a valid listening pose.
    pub fn set_listener_enabled(&mut self, enabled: bool) {
        if enabled == self.listener_enabled {
            return;
        }
        self.listener_enabled = enabled;
        let keys: Vec<_> = self.sources.keys().copied().collect();
        for key in keys {
            self.update_spatial(key);
        }
    }
    fn update_spatial(&mut self, key: SourceKey) {
        let Some(source) = self.sources.get(&key) else {
            return;
        };
        let (attenuation, panning) = spatial(
            &source.config,
            source.position,
            self.listener,
            self.listener_enabled,
        );
        source.track.borrow_mut().set_volume(
            db(attenuation),
            tween(if self.listener_enabled { 0.02 } else { 0.0 }),
        );
        for voice in self.voices.iter_mut().filter(|v| v.key == key) {
            if let Some((config, position)) = &mut voice.spatial {
                if Rc::ptr_eq(&voice._track, &source.track) {
                    *position = source.position;
                }
                let (gain, pan) = spatial(config, *position, self.listener, self.listener_enabled);
                voice._track.borrow_mut().set_volume(
                    db(gain),
                    tween(if self.listener_enabled { 0.02 } else { 0.0 }),
                );
                voice.handle.set_panning(pan as f32, tween(0.02));
            } else if voice.ending.is_none() {
                voice.handle.set_panning(panning as f32, tween(0.02));
            }
        }
    }
    pub fn set_run_paused(&mut self, paused: bool) {
        if paused == self.run_paused {
            return;
        }
        self.run_paused = paused;
        // Pausing the buses freezes every child cursor, including fading tails,
        // without overwriting each source's independent manual pause state.
        for bus in &mut self.buses {
            if paused {
                bus.pause(tween(0.0));
            } else {
                bus.resume(tween(0.0));
            }
        }
    }
    pub fn set_bus_volume(&mut self, bus: AudioBus, volume: f64) -> Result<(), String> {
        bounded(volume, 0.0, 1.0, "bus volume")?;
        self.buses[bus.index()].set_volume(db(volume), tween(0.02));
        Ok(())
    }
    pub fn set_master_volume(&mut self, volume: f64) -> Result<(), String> {
        bounded(volume, 0.0, 1.0, "master volume")?;
        self.manager
            .main_track()
            .set_volume(db(volume), tween(0.02));
        Ok(())
    }
    /// Ends this owner immediately and suppresses all its pending completions.
    pub fn retire_owner(&mut self, owner: OwnerKey) {
        let keys: BTreeSet<_> = self
            .sources
            .iter()
            .filter(|(_, s)| s.owner == owner)
            .map(|(k, _)| *k)
            .collect();
        for voice in self.voices.iter_mut().filter(|v| v.owner == owner) {
            voice.handle.stop(tween(0.0));
        }
        self.voices.retain(|v| v.owner != owner);
        self.sources.retain(|_, s| s.owner != owner);
        self.events.retain(|event| !keys.contains(&event.key));
        self.mounted.remove(&owner);
        if self.retired.len() < MAX_RETIRED_OWNERS {
            self.retired.insert(owner);
        } else {
            self.retirement_exhausted = true;
        }
    }
    fn collect_finished(&mut self) {
        let mut index = 0;
        while index < self.voices.len() {
            if self.voices[index].handle.state() == PlaybackState::Stopped {
                let voice = self.voices.remove(index);
                self.events.push_back(PlaybackEvent {
                    key: voice.key,
                    serial: voice.serial,
                    reason: voice.ending.unwrap_or(EndReason::Natural),
                });
            } else {
                index += 1;
            }
        }
    }
    pub fn poll_events(&mut self) -> Vec<PlaybackEvent> {
        let status = self.device_status();
        self.collect_finished();
        if status == DeviceStatus::Running && !self.run_paused {
            let owners: Vec<_> = self.mounted.iter().copied().collect();
            for owner in owners {
                let _ = self.start_autoplay(owner);
            }
        }
        self.events.drain(..).collect()
    }
}

fn tween(seconds: f64) -> Tween {
    Tween {
        duration: Duration::from_secs_f64(seconds),
        ..Default::default()
    }
}
fn db(volume: f64) -> Decibels {
    if volume <= 0.0 {
        Decibels::SILENCE
    } else {
        Decibels((20.0 * volume.log10()) as f32)
    }
}
fn spatial(
    config: &SourceConfig,
    position: [f64; 3],
    listener: ListenerPose,
    listener_enabled: bool,
) -> (f64, f64) {
    if config.spatial_mode == AudioSpatialMode::TwoD {
        return (1.0, 0.0);
    }
    if !listener_enabled {
        return (0.0, 0.0);
    }
    let delta = std::array::from_fn::<_, 3, _>(|i| position[i] - listener.position[i]);
    let distance = delta.iter().map(|v| v * v).sum::<f64>().sqrt();
    let t = ((distance - config.inner_radius) / (config.outer_radius - config.inner_radius))
        .clamp(0.0, 1.0);
    let attenuation = match config.attenuation {
        AudioAttenuation::Linear => 1.0 - t,
        AudioAttenuation::Smooth => 1.0 - t * t * (3.0 - 2.0 * t),
    };
    let panning = if distance < 1.0e-12 {
        0.0
    } else {
        delta
            .iter()
            .zip(listener.right)
            .map(|(d, r)| d * r)
            .sum::<f64>()
            / distance
    };
    (attenuation, panning.clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    fn transport_engine() -> AudioEngine {
        let mut engine = AudioEngine::new().unwrap();
        let data = kira::sound::static_sound::StaticSoundData {
            sample_rate: 8_000,
            frames: vec![kira::Frame::from_mono(0.25); 64_000].into(),
            settings: Default::default(),
            slice: None,
        };
        let clip = Arc::new(AudioClip {
            metadata: ClipMetadata {
                sample_rate: 8_000,
                channels: 1,
                duration_seconds: 8.0,
                decoded_bytes: 64_000 * std::mem::size_of::<kira::Frame>(),
            },
            mono: data.clone(),
            stereo: data,
        });
        engine
            .install_source(
                SourceKey(1),
                OwnerKey(1),
                SourceConfig {
                    looping: true,
                    spatial_mode: AudioSpatialMode::TwoD,
                    fade_in_seconds: 0.0,
                    fade_out_seconds: 0.0,
                    ..Default::default()
                },
                clip,
                [0.; 3],
            )
            .unwrap();
        engine.mount_owner(OwnerKey(1)).unwrap();
        engine
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn render(engine: &mut AudioEngine, blocks: usize) {
        for _ in 0..blocks {
            engine.manager.backend_mut().0.on_start_processing();
            engine.manager.backend_mut().0.process();
        }
        engine.manager.backend_mut().0.on_start_processing();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn seek_without_voice_sets_first_continuous_start_and_play_stays_idempotent() {
        let mut engine = transport_engine();
        engine.seek(SourceKey(1), 4.0).unwrap();
        assert!(engine.voices.is_empty());
        assert_eq!(engine.continuous_position(SourceKey(1)), None);
        let serial = engine.play(SourceKey(1), false).unwrap();
        assert_eq!(engine.continuous_position(SourceKey(1)), Some((4.0, true)));
        render(&mut engine, 10);
        assert!((engine.continuous_position(SourceKey(1)).unwrap().0 - 4.02).abs() < 0.001);
        assert_eq!(engine.play(SourceKey(1), false).unwrap(), serial);
        assert_eq!(engine.voices.len(), 1);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn seek_playing_and_paused_keeps_pause_and_resumes_at_new_cursor() {
        let mut engine = transport_engine();
        engine.play(SourceKey(1), false).unwrap();
        render(&mut engine, 10);
        engine.seek(SourceKey(1), 6.0).unwrap();
        render(&mut engine, 10);
        let position = engine.continuous_position(SourceKey(1)).unwrap();
        assert!(
            position.1 && (position.0 - 6.02).abs() < 0.001,
            "{position:?}"
        );
        engine.pause(SourceKey(1)).unwrap();
        render(&mut engine, 2);
        let before_seek = engine.continuous_position(SourceKey(1)).unwrap();
        engine.seek(SourceKey(1), 2.0).unwrap();
        render(&mut engine, 2);
        let paused = engine.continuous_position(SourceKey(1)).unwrap();
        // Kira reports the last emitted sample while paused, not a requested cursor.
        assert_eq!(paused, before_seek);
        assert!(!paused.1);
        render(&mut engine, 20);
        assert_eq!(engine.continuous_position(SourceKey(1)), Some(paused));
        engine.resume(SourceKey(1)).unwrap();
        render(&mut engine, 10);
        let resumed = engine.continuous_position(SourceKey(1)).unwrap();
        assert!(resumed.1 && (resumed.0 - 2.02).abs() < 0.001, "{resumed:?}");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn seek_rejects_invalid_times_before_mutation_and_ignores_one_shots() {
        let mut engine = transport_engine();
        // Public display metadata must not expand the actual decoded PCM bound.
        Arc::get_mut(&mut engine.sources.get_mut(&SourceKey(1)).unwrap().clip)
            .unwrap()
            .metadata
            .duration_seconds = 1_000.0;
        engine.seek(SourceKey(1), 4.0).unwrap();
        for time in [-1.0, 8.001, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(engine.seek(SourceKey(1), time).is_err());
            assert_eq!(engine.sources[&SourceKey(1)].continuous_start_seconds, 4.0);
            assert!(engine.voices.is_empty());
            assert_eq!(engine.next_serial, 1);
        }
        engine.play(SourceKey(1), true).unwrap();
        assert_eq!(engine.voices[0].handle.position(), 0.0);
        assert_eq!(engine.continuous_position(SourceKey(1)), None);
        engine.seek(SourceKey(1), 6.0).unwrap();
        render(&mut engine, 10);
        assert!(engine.voices[0].handle.position() < 0.03);
        engine.play(SourceKey(1), false).unwrap();
        assert_eq!(engine.continuous_position(SourceKey(1)), Some((6.0, true)));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn stop_resets_next_start_and_retirement_cannot_revive_sought_source() {
        let mut engine = transport_engine();
        engine.seek(SourceKey(1), 4.0).unwrap();
        engine.stop(SourceKey(1)).unwrap();
        engine.play(SourceKey(1), false).unwrap();
        assert_eq!(engine.continuous_position(SourceKey(1)), Some((0.0, true)));
        engine.stop(SourceKey(1)).unwrap();
        assert_eq!(engine.continuous_position(SourceKey(1)), None);
        render(&mut engine, 2);
        engine.poll_events();
        engine.seek(SourceKey(1), 8.0).unwrap();
        assert_eq!(engine.sources[&SourceKey(1)].continuous_start_seconds, 8.0);
        engine.retire_owner(OwnerKey(1));
        assert!(engine.seek(SourceKey(1), 0.0).is_err());
        assert!(engine.play(SourceKey(1), false).is_err());
        assert_eq!(engine.continuous_position(SourceKey(1)), None);
        assert!(engine.voices.is_empty());
        assert!(engine.poll_events().is_empty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn positioned_loop_follows_requested_rates_and_run_pause_freezes_it() {
        for pitch in [0.5, 1.0, 2.0] {
            let mut engine = transport_engine();
            engine.seek(SourceKey(1), 7.99).unwrap();
            engine.set_pitch(SourceKey(1), pitch).unwrap();
            engine.play(SourceKey(1), false).unwrap();
            render(&mut engine, 20);
            let position = engine.continuous_position(SourceKey(1)).unwrap();
            let expected = (7.99 + 0.04 * pitch) % 8.0;
            assert!(
                position.1 && (position.0 - expected).abs() < 0.001,
                "pitch={pitch}, observed={position:?}, expected={expected}"
            );
            engine.set_run_paused(true);
            render(&mut engine, 2);
            let held = engine.continuous_position(SourceKey(1)).unwrap();
            assert!(!held.1);
            render(&mut engine, 20);
            assert_eq!(engine.continuous_position(SourceKey(1)), Some(held));
            engine.set_run_paused(false);
            render(&mut engine, 20);
            assert!(engine.continuous_position(SourceKey(1)).unwrap().0 > held.0);
        }
    }

    #[test]
    fn missing_listener_mutes_only_spatial_sources_without_moving_them() {
        let mut config = SourceConfig::default();
        let position = [3.0, 4.0, 0.0];
        assert_eq!(
            spatial(&config, position, ListenerPose::default(), false),
            (0.0, 0.0)
        );
        config.spatial_mode = AudioSpatialMode::TwoD;
        assert_eq!(
            spatial(&config, position, ListenerPose::default(), false),
            (1.0, 0.0)
        );
        assert_eq!(position, [3.0, 4.0, 0.0]);
    }

    #[test]
    fn distance_attenuation_and_listener_right_control_gain_and_stereo() {
        let mut config = SourceConfig {
            inner_radius: 2.0,
            outer_radius: 10.0,
            ..Default::default()
        };
        let listener = ListenerPose::default();
        assert_eq!(
            spatial(&config, [1.0, 0.0, 0.0], listener, true),
            (1.0, 1.0)
        );
        assert_eq!(
            spatial(&config, [-6.0, 0.0, 0.0], listener, true),
            (0.5, -1.0)
        );
        assert_eq!(
            spatial(&config, [20.0, 0.0, 0.0], listener, true),
            (0.0, 1.0)
        );
        config.attenuation = AudioAttenuation::Smooth;
        assert_eq!(
            spatial(&config, [6.0, 0.0, 0.0], listener, true),
            (0.5, 1.0)
        );
        assert_eq!(spatial(&config, [0.0; 3], listener, true), (1.0, 0.0));
    }
}
