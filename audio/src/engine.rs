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
        if !one_shot {
            if let Some(voice) = self
                .voices
                .iter()
                .find(|v| v.key == key && !v.one_shot && v.ending.is_none())
            {
                return Ok(voice.serial);
            }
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
        if active >= usize::from(config.max_voices) {
            if let Some(oldest) = self
                .voices
                .iter_mut()
                .find(|v| v.key == key && v.ending.is_none())
            {
                oldest.handle.stop(tween(config.fade_out_seconds));
                oldest.ending = Some(EndReason::Stolen);
            }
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
        let fade = self
            .sources
            .get(&key)
            .ok_or("audio source missing")?
            .config
            .fade_out_seconds;
        self.end_voices(key, EndReason::Stopped, fade);
        Ok(())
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
