//! Device-independent image navigation. This state never changes a project or image resource.

use math::{Rect, Vec2};

const MIN_ZOOM: f32 = 1.0 / 16384.0;
const MAX_ZOOM: f32 = 64.0;
const FIT_MARGIN: f32 = 24.0;

/// Positions are logical pixels relative to the image viewport, before image transforms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageViewIntent {
    Fit,
    Original,
    ZoomAt { factor: f32, anchor: Option<Vec2> },
    Pan(Vec2),
    BeginPan(Vec2),
    UpdatePan(Vec2),
    EndPan(Vec2),
    CancelPan,
    Rotate(i8),
    CycleBackground,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageBackground {
    #[default]
    Checker,
    Dark,
    Light,
}

impl ImageBackground {
    pub fn label(self) -> &'static str {
        match self {
            Self::Checker => "棋盘格",
            Self::Dark => "深色",
            Self::Light => "浅色",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PanDraft {
    origin: Vec2,
    baseline: Vec2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageViewState {
    source: Vec2,
    viewport: Vec2,
    zoom: f32,
    pan: Vec2,
    quarter_turns: u8,
    fit: bool,
    background: ImageBackground,
    draft: Option<PanDraft>,
}

impl Default for ImageViewState {
    fn default() -> Self {
        Self {
            source: Vec2::ZERO,
            viewport: Vec2::ZERO,
            zoom: 1.0,
            pan: Vec2::ZERO,
            quarter_turns: 0,
            fit: true,
            background: ImageBackground::Checker,
            draft: None,
        }
    }
}

impl ImageViewState {
    /// A different source starts at Fit; an unchanged projection must not call this each frame.
    pub fn set_source(&mut self, width: u32, height: u32) {
        self.source = Vec2::new(width as f32, height as f32);
        self.quarter_turns = 0;
        self.draft = None;
        self.fit = true;
        self.fit_image();
    }

    /// A retained tab may re-decode its resource after eviction or a new source revision.
    /// Keep navigation preferences; a new tab still initializes at Fit via `set_source`.
    pub fn refresh_source(&mut self, width: u32, height: u32) {
        if self.source.x <= 0.0 || self.source.y <= 0.0 {
            self.set_source(width, height);
            return;
        }
        self.cancel_pan();
        self.source = Vec2::new(width as f32, height as f32);
        if self.fit {
            self.fit_image();
        } else {
            self.clamp_pan();
        }
    }

    pub fn set_viewport(&mut self, size: Vec2) {
        if !finite(size) || size.x < 0.0 || size.y < 0.0 || size == self.viewport {
            return;
        }
        self.cancel_pan();
        self.viewport = size;
        if self.fit {
            self.fit_image();
        } else {
            self.clamp_pan();
        }
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    #[cfg(test)]
    pub fn pan(&self) -> Vec2 {
        self.pan
    }

    pub fn is_fit(&self) -> bool {
        self.fit
    }

    pub fn rotation_degrees(&self) -> u16 {
        u16::from(self.quarter_turns) * 90
    }

    pub fn radians(&self) -> f32 {
        f32::from(self.quarter_turns) * std::f32::consts::FRAC_PI_2
    }

    pub fn background(&self) -> ImageBackground {
        self.background
    }

    #[cfg(test)]
    pub fn has_pan_draft(&self) -> bool {
        self.draft.is_some()
    }

    /// Unrotated source rectangle; the renderer rotates this about its center.
    pub fn image_rect(&self) -> Rect {
        let center = self.viewport * 0.5 + self.pan;
        let half = self.source * (self.zoom * 0.5);
        Rect::from_min_max(center - half, center + half)
    }

    pub fn rotated_size(&self) -> Vec2 {
        let size = if self.quarter_turns.is_multiple_of(2) {
            self.source
        } else {
            Vec2::new(self.source.y, self.source.x)
        };
        size * self.zoom
    }

    pub fn apply(&mut self, intent: ImageViewIntent) -> bool {
        let before = self.clone();
        if matches!(intent, ImageViewIntent::CycleBackground) {
            self.cancel_pan();
            self.background = match self.background {
                ImageBackground::Checker => ImageBackground::Dark,
                ImageBackground::Dark => ImageBackground::Light,
                ImageBackground::Light => ImageBackground::Checker,
            };
            return true;
        }
        if self.source.x <= 0.0 || self.source.y <= 0.0 {
            return false;
        }
        match intent {
            ImageViewIntent::Fit => {
                self.cancel_pan();
                self.fit = true;
                self.fit_image();
            }
            ImageViewIntent::Original => {
                self.cancel_pan();
                self.fit = false;
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
            }
            ImageViewIntent::ZoomAt { factor, anchor }
                if factor.is_finite() && factor > 0.0 && anchor.is_none_or(finite) =>
            {
                self.cancel_pan();
                let anchor = anchor.unwrap_or(self.viewport * 0.5);
                let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
                let ratio = zoom / self.zoom;
                let center = self.viewport * 0.5;
                self.pan = anchor - center - (anchor - center - self.pan) * ratio;
                self.zoom = zoom;
                self.fit = false;
                self.clamp_pan();
            }
            ImageViewIntent::Pan(delta) if finite(delta) => {
                self.cancel_pan();
                self.pan += delta;
                self.fit = false;
                self.clamp_pan();
            }
            ImageViewIntent::BeginPan(origin) if finite(origin) => {
                self.cancel_pan();
                self.draft = Some(PanDraft {
                    origin,
                    baseline: self.pan,
                });
            }
            ImageViewIntent::UpdatePan(position) if finite(position) => {
                self.update_pan(position);
            }
            ImageViewIntent::EndPan(position) if finite(position) => {
                self.update_pan(position);
                if self.draft.is_some_and(|draft| self.pan != draft.baseline) {
                    self.fit = false;
                }
                self.draft = None;
            }
            ImageViewIntent::CancelPan => self.cancel_pan(),
            ImageViewIntent::Rotate(turns) => {
                self.cancel_pan();
                self.quarter_turns =
                    (i16::from(self.quarter_turns) + i16::from(turns)).rem_euclid(4) as u8;
                self.pan = Vec2::ZERO;
                if self.fit {
                    self.fit_image();
                }
            }
            _ => {}
        }
        *self != before
    }

    fn update_pan(&mut self, position: Vec2) {
        if let Some(draft) = self.draft {
            self.pan = draft.baseline + position - draft.origin;
            self.clamp_pan();
        }
    }

    fn cancel_pan(&mut self) {
        if let Some(draft) = self.draft.take() {
            self.pan = draft.baseline;
        }
    }

    fn fit_image(&mut self) {
        self.pan = Vec2::ZERO;
        if self.source.x <= 0.0 || self.source.y <= 0.0 {
            self.zoom = 1.0;
            return;
        }
        let source = if self.quarter_turns.is_multiple_of(2) {
            self.source
        } else {
            Vec2::new(self.source.y, self.source.x)
        };
        let available = Vec2::new(
            (self.viewport.x - FIT_MARGIN * 2.0).max(1.0),
            (self.viewport.y - FIT_MARGIN * 2.0).max(1.0),
        );
        self.zoom = (available.x / source.x)
            .min(available.y / source.y)
            .clamp(MIN_ZOOM, MAX_ZOOM);
    }

    fn clamp_pan(&mut self) {
        // Keep at least a small part of the image reachable, without breaking aspect or anchoring.
        let limit = (self.viewport + self.rotated_size()) * 0.5 - Vec2::splat(24.0);
        self.pan = Vec2::new(
            self.pan.x.clamp(-limit.x.max(0.0), limit.x.max(0.0)),
            self.pan.y.clamp(-limit.y.max(0.0), limit.y.max(0.0)),
        );
    }
}

fn finite(value: Vec2) -> bool {
    value.x.is_finite() && value.y.is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(width: u32, height: u32) -> ImageViewState {
        let mut state = ImageViewState::default();
        state.set_viewport(Vec2::new(800.0, 600.0));
        state.set_source(width, height);
        state
    }

    #[test]
    fn fit_preserves_extreme_aspect_and_follows_viewport_and_rotation() {
        let mut state = state(16000, 200);
        assert!((state.image_rect().width() / state.image_rect().height() - 80.0).abs() < 0.001);
        assert!(state.rotated_size().x <= 752.001);
        state.apply(ImageViewIntent::Rotate(1));
        assert!(state.rotated_size().y <= 552.001);
        state.set_viewport(Vec2::new(300.0, 900.0));
        assert!(state.rotated_size().y <= 852.001);
        assert_eq!(state.rotation_degrees(), 90);
        state.apply(ImageViewIntent::Original);
        assert_eq!(state.zoom(), 1.0);
        assert_eq!(state.image_rect().size(), Vec2::new(16000.0, 200.0));
        state.set_viewport(Vec2::new(800.0, 600.0));
        assert_eq!(state.zoom(), 1.0);
    }

    #[test]
    fn zoom_keeps_the_pixel_at_the_anchor_stationary() {
        let mut state = state(1024, 768);
        let anchor = Vec2::new(570.0, 380.0);
        let source_before = (anchor - state.image_rect().min) / state.zoom();
        state.apply(ImageViewIntent::ZoomAt {
            factor: 1.25,
            anchor: Some(anchor),
        });
        let source_after = (anchor - state.image_rect().min) / state.zoom();
        assert!((source_before - source_after).length() < 0.001);
    }

    #[test]
    fn pan_cancellation_restores_only_the_current_navigation_draft() {
        let mut state = state(2048, 1024);
        state.apply(ImageViewIntent::Pan(Vec2::new(22.0, 15.0)));
        let before = state.clone();
        state.apply(ImageViewIntent::BeginPan(Vec2::new(10.0, 20.0)));
        state.apply(ImageViewIntent::UpdatePan(Vec2::new(90.0, 100.0)));
        assert_ne!(state.pan(), before.pan());
        state.apply(ImageViewIntent::CancelPan);
        assert_eq!(state, before);
        state.apply(ImageViewIntent::BeginPan(Vec2::new(10.0, 20.0)));
        state.apply(ImageViewIntent::EndPan(Vec2::new(110.0, 120.0)));
        assert_eq!(state.pan(), before.pan() + Vec2::splat(100.0));
        assert!(!state.has_pan_draft());
    }

    #[test]
    fn invalid_navigation_is_rejected_and_background_never_rewrites_source() {
        let mut state = state(1200, 800);
        let before = state.clone();
        for intent in [
            ImageViewIntent::Pan(Vec2::splat(f32::NAN)),
            ImageViewIntent::ZoomAt {
                factor: -1.0,
                anchor: None,
            },
            ImageViewIntent::ZoomAt {
                factor: 2.0,
                anchor: Some(Vec2::splat(f32::INFINITY)),
            },
        ] {
            assert!(!state.apply(intent));
        }
        assert_eq!(state, before);
        for _ in 0..3 {
            state.apply(ImageViewIntent::CycleBackground);
        }
        assert_eq!(state, before);
    }
}
