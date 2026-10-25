//! 声音作者控件：完整候选值仅为临时草稿，Project Command 由 Host 提交。
use cell_3d::{asset::AssetRef, audio::*, document::SceneComponentKind};
use db::{AssetId, AssetRevisionId};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId, WidgetVisibility,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
/// Host 授权声音目录中的一个具名资源及可选精确版本，不携带音频字节。
pub struct AudioClipOption {
    pub asset: AssetId,
    pub label: String,
    pub revision: Option<AssetRevisionId>,
}
/// 单组件声音面板的只读输入帧，携带配置、可编辑性、目录及试听/主监听器能力。
pub struct AudioControlsFrame<'a> {
    pub kind: &'a SceneComponentKind,
    pub editable: bool,
    pub preserve_numbers: bool,
    pub options: &'a [AudioClipOption],
    pub is_main: bool,
    pub can_main: bool,
    pub preview_allowed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AudioField {
    Volume,
    Pitch,
    InnerRadius,
    OuterRadius,
    MaxVoices,
    FadeIn,
    FadeOut,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AudioIntent {
    Enabled(bool),
    Autoplay(bool),
    Looping(bool),
    Clip(Option<AssetRef>),
    SpatialMode(AudioSpatialMode),
    Attenuation(AudioAttenuation),
    Bus(AudioBus),
    Overflow(AudioOverflow),
    Number(AudioField, f64),
}
/// 替换上次合法草稿前先校验完整配置，包括整数并发数限制。
pub fn apply_intent(kind: &mut SceneComponentKind, intent: AudioIntent) -> Result<(), String> {
    let mut candidate = kind.clone();
    match &mut candidate {
        SceneComponentKind::AudioListener(listener) => match intent {
            AudioIntent::Enabled(value) => listener.enabled = value,
            _ => return Err("监听器不支持此声源参数".into()),
        },
        SceneComponentKind::AudioSource(source) => {
            match intent {
                AudioIntent::Enabled(v) => source.enabled = v,
                AudioIntent::Autoplay(v) => source.autoplay = v,
                AudioIntent::Looping(v) => source.looping = v,
                AudioIntent::Clip(v) => source.clip = v,
                AudioIntent::SpatialMode(v) => source.spatial_mode = v,
                AudioIntent::Attenuation(v) => source.attenuation = v,
                AudioIntent::Bus(v) => source.bus = v,
                AudioIntent::Overflow(v) => source.overflow = v,
                AudioIntent::Number(field, v) => match field {
                    AudioField::Volume => source.volume = v,
                    AudioField::Pitch => source.pitch = v,
                    AudioField::InnerRadius => source.inner_radius = v,
                    AudioField::OuterRadius => source.outer_radius = v,
                    AudioField::FadeIn => source.fade_in_seconds = v,
                    AudioField::FadeOut => source.fade_out_seconds = v,
                    AudioField::MaxVoices => {
                        if !v.is_finite() || v.fract() != 0.0 || !(1.0..=32.0).contains(&v) {
                            return Err("同时播放数必须是 1 到 32 的整数".into());
                        }
                        source.max_voices = v as u16;
                    }
                },
            }
            source.validate().map_err(|e| e.to_string())?;
        }
        _ => return Err("所选组件不是声音组件".into()),
    }
    *kind = candidate;
    Ok(())
}
const FIELDS: [(AudioField, &str); 7] = [
    (AudioField::Volume, "volume"),
    (AudioField::Pitch, "pitch"),
    (AudioField::InnerRadius, "inner-radius"),
    (AudioField::OuterRadius, "outer-radius"),
    (AudioField::MaxVoices, "max-voices"),
    (AudioField::FadeIn, "fade-in"),
    (AudioField::FadeOut, "fade-out"),
];
/// 保留音源/监听器字段身份并投影参数，输出类型化意图，不负责播放或作者提交。
pub struct AudioControls {
    root: WidgetId,
    source: WidgetId,
    spatial: WidgetId,
    listener: WidgetId,
    enabled: WidgetId,
    autoplay: WidgetId,
    looping: WidgetId,
    clip: WidgetId,
    pin: WidgetId,
    mode: WidgetId,
    attenuation: WidgetId,
    bus: WidgetId,
    overflow: WidgetId,
    main: WidgetId,
    main_row: WidgetId,
    preview: WidgetId,
    stop: WidgetId,
    status: WidgetId,
    numbers: BTreeMap<AudioField, WidgetId>,
    editable: bool,
    can_main: bool,
    can_preview: bool,
    is_audio: bool,
    is_source: bool,
    current_clip: Option<AssetRef>,
    options: Vec<AudioClipOption>,
    generation: u64,
    frame_generation: u64,
    frame_editable: bool,
    frame_preview: bool,
    frame_clip: Option<AssetRef>,
}
impl AudioControls {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |suffix: &str| {
            output
                .id(&format!("scene-audio-{suffix}"))
                .ok_or_else(|| DeclarativeError::Build {
                    tag: "AudioControls".into(),
                    message: format!("missing audio {suffix}"),
                })
        };
        Ok(Self {
            root: id("parameters")?,
            source: id("source")?,
            spatial: id("spatial")?,
            listener: id("listener")?,
            enabled: id("enabled")?,
            autoplay: id("autoplay")?,
            looping: id("looping")?,
            clip: id("clip")?,
            pin: id("pin")?,
            mode: id("mode")?,
            attenuation: id("attenuation")?,
            bus: id("bus")?,
            overflow: id("overflow")?,
            main: id("main")?,
            main_row: id("main-row")?,
            preview: id("preview")?,
            stop: id("stop")?,
            status: id("status")?,
            numbers: FIELDS
                .into_iter()
                .map(|(f, n)| Ok((f, id(n)?)))
                .collect::<Result<_, DeclarativeError>>()?,
            editable: false,
            can_main: false,
            can_preview: false,
            is_audio: false,
            is_source: false,
            current_clip: None,
            options: vec![],
            generation: 0,
            frame_generation: 0,
            frame_editable: false,
            frame_preview: false,
            frame_clip: None,
        })
    }
    pub fn control_id(&self, name: &str) -> Option<WidgetId> {
        let suffix = name.strip_prefix("scene-audio-")?;
        match suffix {
            "enabled" => Some(self.enabled),
            "autoplay" => Some(self.autoplay),
            "looping" => Some(self.looping),
            "clip" => Some(self.clip),
            "pin" => Some(self.pin),
            "mode" => Some(self.mode),
            "attenuation" => Some(self.attenuation),
            "bus" => Some(self.bus),
            "overflow" => Some(self.overflow),
            "main" => Some(self.main),
            "preview" => Some(self.preview),
            "stop" => Some(self.stop),
            "status" => Some(self.status),
            _ => FIELDS
                .iter()
                .find(|(_, n)| *n == suffix)
                .and_then(|(f, _)| self.numbers.get(f).copied()),
        }
    }
    pub fn begin_frame(&mut self) {
        self.frame_generation = self.generation;
        self.frame_editable = self.editable;
        self.frame_preview = self.can_preview;
        self.frame_clip = self.current_clip;
    }
    pub fn owns_parameter_edit(&self, source: WidgetId) -> bool {
        self.editable && self.numbers.values().any(|id| *id == source)
    }
    pub fn action(
        &self,
        action: &UiAction,
    ) -> Option<crate::inspector_parameters::ParameterIntent> {
        use crate::inspector_parameters::ParameterIntent as P;
        if !self.is_audio {
            return None;
        }
        if action.kind == UiActionKind::Activated {
            if action.source == self.stop && self.is_source {
                return Some(P::AudioPreview(false));
            }
            if action.source == self.preview && self.can_preview && self.frame_preview {
                return Some(P::AudioPreview(true));
            }
        }
        if !self.editable || !self.frame_editable || self.generation != self.frame_generation {
            return None;
        }
        if action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(v) = action.value
        {
            if action.source == self.main && self.can_main {
                return Some(P::SetMainAudioListener(v));
            }
            let intent = if action.source == self.enabled {
                AudioIntent::Enabled(v)
            } else if action.source == self.autoplay {
                AudioIntent::Autoplay(v)
            } else if action.source == self.looping {
                AudioIntent::Looping(v)
            } else if action.source == self.pin {
                if self.current_clip != self.frame_clip {
                    return None;
                }
                let mut clip = self.current_clip?;
                clip.revision = if v {
                    Some(
                        self.options
                            .iter()
                            .find(|o| o.asset == clip.asset)?
                            .revision?,
                    )
                } else {
                    None
                };
                AudioIntent::Clip(Some(clip))
            } else {
                return None;
            };
            return Some(P::Audio(intent));
        }
        if matches!(
            action.kind,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
        ) && let UiActionValue::Number(v) = action.value
        {
            return self
                .numbers
                .iter()
                .find(|(_, id)| **id == action.source)
                .map(|(f, _)| P::Audio(AudioIntent::Number(*f, v)));
        }
        if action.kind != UiActionKind::SelectionChanged {
            return None;
        }
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        else {
            return None;
        };
        let intent = if action.source == self.clip {
            let suffix = key.strip_prefix(&format!("{}:", self.generation))?;
            if suffix == "none" {
                AudioIntent::Clip(None)
            } else {
                let option = self.options.get(suffix.parse::<usize>().ok()?)?;
                AudioIntent::Clip(Some(AssetRef {
                    asset: option.asset,
                    revision: None,
                }))
            }
        } else if action.source == self.mode {
            AudioIntent::SpatialMode(match key.as_str() {
                "2d" => AudioSpatialMode::TwoD,
                "3d" => AudioSpatialMode::ThreeD,
                _ => return None,
            })
        } else if action.source == self.attenuation {
            AudioIntent::Attenuation(match key.as_str() {
                "linear" => AudioAttenuation::Linear,
                "smooth" => AudioAttenuation::Smooth,
                _ => return None,
            })
        } else if action.source == self.bus {
            AudioIntent::Bus(match key.as_str() {
                "effects" => AudioBus::Effects,
                "ambience" => AudioBus::Ambience,
                "music" => AudioBus::Music,
                "voice" => AudioBus::Voice,
                _ => return None,
            })
        } else if action.source == self.overflow {
            AudioIntent::Overflow(match key.as_str() {
                "oldest" => AudioOverflow::StopOldest,
                "prevent" => AudioOverflow::PreventNew,
                _ => return None,
            })
        } else {
            return None;
        };
        Some(P::Audio(intent))
    }
    pub fn sync(&mut self, ui: &mut DeclarativeUi, frame: AudioControlsFrame<'_>) {
        let AudioControlsFrame {
            kind,
            editable,
            preserve_numbers,
            options,
            is_main,
            can_main,
            preview_allowed,
        } = frame;
        self.is_audio = matches!(
            kind,
            SceneComponentKind::AudioSource(_) | SceneComponentKind::AudioListener(_)
        );
        self.is_source = matches!(kind, SceneComponentKind::AudioSource(_));
        self.editable = editable && self.is_audio;
        self.can_main = can_main;
        show(ui, self.root, self.is_audio);
        show(ui, self.source, self.is_source);
        show(ui, self.listener, self.is_audio && !self.is_source);
        if !self.is_audio {
            return;
        }
        let enabled = match kind {
            SceneComponentKind::AudioSource(v) => v.enabled,
            SceneComponentKind::AudioListener(v) => v.enabled,
            _ => false,
        };
        checked(ui, self.enabled, enabled, self.editable);
        show(ui, self.main_row, !self.is_source && can_main);
        checked(ui, self.main, is_main, self.editable && can_main);
        let SceneComponentKind::AudioSource(source) = kind else {
            return;
        };
        self.current_clip = source.clip;
        self.can_preview = preview_allowed
            && source.enabled
            && source
                .clip
                .is_some_and(|clip| options.iter().any(|option| option.asset == clip.asset));
        if self.options != options {
            self.options = options.to_vec();
            self.generation = self.generation.wrapping_add(1);
            let mut items = vec![eui::SelectOption::new(
                format!("{}:none", self.generation),
                "无声音",
            )];
            items.extend(self.options.iter().enumerate().map(|(i, o)| {
                eui::SelectOption::new(format!("{}:{i}", self.generation), &o.label)
            }));
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.clip, |widget| {
                    let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                    select.set_open(false);
                    select.set_option_items(items);
                });
        }
        let selected = source
            .clip
            .and_then(|c| self.options.iter().position(|o| o.asset == c.asset));
        let key = match (source.clip, selected) {
            (None, _) => Some(format!("{}:none", self.generation)),
            (_, Some(i)) => Some(format!("{}:{i}", self.generation)),
            _ => None,
        };
        select(ui, self.clip, key.as_deref(), self.editable);
        let pin_available = source
            .clip
            .and_then(|c| self.options.iter().find(|o| o.asset == c.asset))
            .is_some_and(|o| o.revision.is_some());
        checked(
            ui,
            self.pin,
            source.clip.is_some_and(|c| c.revision.is_some()),
            self.editable && pin_available,
        );
        checked(ui, self.autoplay, source.autoplay, self.editable);
        checked(ui, self.looping, source.looping, self.editable);
        select(
            ui,
            self.mode,
            Some(match source.spatial_mode {
                AudioSpatialMode::TwoD => "2d",
                AudioSpatialMode::ThreeD => "3d",
            }),
            self.editable,
        );
        select(
            ui,
            self.attenuation,
            Some(match source.attenuation {
                AudioAttenuation::Linear => "linear",
                AudioAttenuation::Smooth => "smooth",
            }),
            self.editable,
        );
        select(
            ui,
            self.bus,
            Some(match source.bus {
                AudioBus::Effects => "effects",
                AudioBus::Ambience => "ambience",
                AudioBus::Music => "music",
                AudioBus::Voice => "voice",
            }),
            self.editable,
        );
        select(
            ui,
            self.overflow,
            Some(match source.overflow {
                AudioOverflow::StopOldest => "oldest",
                AudioOverflow::PreventNew => "prevent",
            }),
            self.editable,
        );
        show(
            ui,
            self.spatial,
            source.spatial_mode == AudioSpatialMode::ThreeD,
        );
        for (field, id) in &self.numbers {
            let value = match field {
                AudioField::Volume => source.volume,
                AudioField::Pitch => source.pitch,
                AudioField::InnerRadius => source.inner_radius,
                AudioField::OuterRadius => source.outer_radius,
                AudioField::MaxVoices => f64::from(source.max_voices),
                AudioField::FadeIn => source.fade_in_seconds,
                AudioField::FadeOut => source.fade_out_seconds,
            };
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap();
                    input.set_enabled(self.editable);
                    if !preserve_numbers && input.error().is_none() {
                        input.set_value(value);
                    }
                });
        }
        button(ui, self.preview, self.can_preview);
        button(ui, self.stop, preview_allowed);
        let status = if source.clip.is_none() {
            "绑定声音资源后可以试听"
        } else if selected.is_none() {
            "声音资源不可用或未获授权"
        } else if source.clip.is_some_and(|c| c.revision.is_some()) {
            "已固定声音版本"
        } else {
            "跟随声音资源当前版本"
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(status);
            });
    }
    pub fn cancel_author_drafts(&self, ui: &mut DeclarativeUi) {
        for id in self.numbers.values() {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap();
                    input.cancel_edit();
                    input.clear_error();
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(*id, true);
        }
        for id in [
            self.clip,
            self.mode,
            self.attenuation,
            self.bus,
            self.overflow,
        ] {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Select>()
                        .unwrap()
                        .set_open(false);
                });
        }
    }
    pub fn has_unconfirmed_author_draft(&self, scene: &eui::UiScene) -> bool {
        self.numbers.values().any(|id| {
            scene
                .with_widget(*id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                })
                .unwrap_or(false)
        })
    }
}
fn show(ui: &mut DeclarativeUi, id: WidgetId, visible: bool) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Visibility>()
                .unwrap()
                .set_visibility(if visible {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                });
        });
}
fn checked(ui: &mut DeclarativeUi, id: WidgetId, value: bool, enabled: bool) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            let c = w.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
            c.set_checked(value);
            c.set_enabled(enabled);
        });
}
fn select(ui: &mut DeclarativeUi, id: WidgetId, value: Option<&str>, enabled: bool) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            let s = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
            s.set_value(value);
            s.set_enabled(enabled);
        });
}
fn button(ui: &mut DeclarativeUi, id: WidgetId, enabled: bool) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(enabled);
        });
}
