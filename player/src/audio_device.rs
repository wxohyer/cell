//! One output device for the application. This adapter owns no Project or author data.
use cell_3d::audio as author;
use cell_audio::{AudioEngine, ListenerPose, SourceConfig};
use std::{cell::RefCell, rc::Rc};
pub type SharedAudioDevice = Rc<RefCell<AudioDevice>>;
pub struct AudioDevice {
    engine: Option<AudioEngine>,
    next_identity: u64,
    #[cfg(target_arch = "wasm32")]
    hooks: Vec<(
        web_sys::EventTarget,
        &'static str,
        wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    )>,
}
impl AudioDevice {
    pub fn shared() -> SharedAudioDevice {
        let device = Rc::new(RefCell::new(Self {
            engine: None,
            next_identity: 0,
            #[cfg(target_arch = "wasm32")]
            hooks: Vec::new(),
        }));
        #[cfg(target_arch = "wasm32")]
        Self::install_gesture_hooks(&device);
        device
    }
    pub fn engine(&mut self) -> Result<&mut AudioEngine, String> {
        if self.engine.is_none() {
            self.engine = Some(AudioEngine::new()?);
        }
        Ok(self.engine.as_mut().expect("audio engine initialized"))
    }
    pub fn existing(&mut self) -> Option<&mut AudioEngine> {
        self.engine.as_mut()
    }
    pub fn identity(&mut self) -> Result<u64, String> {
        self.next_identity = self
            .next_identity
            .checked_add(1)
            .ok_or("声音运行身份耗尽")?;
        Ok(self.next_identity)
    }
    pub fn unlock(&mut self) -> Result<(), String> {
        self.engine()?.unlock()
    }
    /// Observe the existing device; it neither resumes output nor creates a second backend.
    /// Browser adapters use this after the synchronous gesture unlock request.
    pub fn activation_ready(&mut self) -> Result<bool, String> {
        let Some(engine) = self.existing() else {
            return Ok(false);
        };
        match engine.device_status() {
            cell_audio::DeviceStatus::Running => Ok(true),
            cell_audio::DeviceStatus::Locked => Ok(false),
            cell_audio::DeviceStatus::Failed(message) => Err(message),
        }
    }
    #[cfg(target_arch = "wasm32")]
    fn install_gesture_hooks(device: &SharedAudioDevice) {
        use wasm_bindgen::JsCast;
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        let target: web_sys::EventTarget = document.unchecked_into();
        for event_name in ["pointerdown", "keydown"] {
            let weak = Rc::downgrade(device);
            let callback =
                wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
                    if !event.is_trusted() {
                        return;
                    }
                    let Some(device) = weak.upgrade() else {
                        return;
                    };
                    let Ok(mut device) = device.try_borrow_mut() else {
                        return;
                    };
                    // Resume synchronously on the real DOM stack; no synthetic input grants activation.
                    if let Ok(engine) = device.engine() {
                        let _ = engine.unlock();
                    }
                })
                    as Box<dyn FnMut(web_sys::Event)>);
            if target
                .add_event_listener_with_callback(event_name, callback.as_ref().unchecked_ref())
                .is_ok()
            {
                device
                    .borrow_mut()
                    .hooks
                    .push((target.clone(), event_name, callback));
            }
        }
    }
}
#[cfg(target_arch = "wasm32")]
impl Drop for AudioDevice {
    fn drop(&mut self) {
        use wasm_bindgen::JsCast;
        for (target, name, callback) in &self.hooks {
            let _ =
                target.remove_event_listener_with_callback(name, callback.as_ref().unchecked_ref());
        }
    }
}
pub fn source_config(source: &author::AudioSource) -> SourceConfig {
    use cell_audio as runtime;
    SourceConfig {
        enabled: source.enabled,
        autoplay: source.autoplay,
        looping: source.looping,
        volume: source.volume,
        pitch: source.pitch,
        spatial_mode: match source.spatial_mode {
            author::AudioSpatialMode::TwoD => runtime::AudioSpatialMode::TwoD,
            author::AudioSpatialMode::ThreeD => runtime::AudioSpatialMode::ThreeD,
        },
        inner_radius: source.inner_radius,
        outer_radius: source.outer_radius,
        attenuation: match source.attenuation {
            author::AudioAttenuation::Linear => runtime::AudioAttenuation::Linear,
            author::AudioAttenuation::Smooth => runtime::AudioAttenuation::Smooth,
        },
        bus: match source.bus {
            author::AudioBus::Effects => runtime::AudioBus::Effects,
            author::AudioBus::Ambience => runtime::AudioBus::Ambience,
            author::AudioBus::Music => runtime::AudioBus::Music,
            author::AudioBus::Voice => runtime::AudioBus::Voice,
        },
        max_voices: source.max_voices,
        overflow: match source.overflow {
            author::AudioOverflow::StopOldest => runtime::AudioOverflow::StopOldest,
            author::AudioOverflow::PreventNew => runtime::AudioOverflow::PreventNew,
        },
        fade_in_seconds: source.fade_in_seconds,
        fade_out_seconds: source.fade_out_seconds,
    }
}
pub fn listener_pose(world: math::core::Affine3d) -> Result<ListenerPose, String> {
    let columns = world.columns();
    let right = columns[0];
    let length = right[0].hypot(right[1]).hypot(right[2]);
    if !length.is_finite() || length <= 1.0e-12 || !world.is_finite() {
        return Err("声音监听器姿态无效".into());
    }
    Ok(ListenerPose {
        position: columns[3],
        right: right.map(|v| v / length),
    })
}
