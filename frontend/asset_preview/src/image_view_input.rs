//! Narrow Input adapter. Only this module interprets image-view pointer buttons and keys.

use crate::image_view_state::ImageViewIntent;
use eui::{
    EventContext, PointerButton, PointerEventKind, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEventKind, UiKey,
};
use math::{Rect, Vec2};

#[derive(Clone, Copy)]
struct Press {
    button: PointerButton,
    origin: Vec2,
    dragging: bool,
}

#[derive(Default)]
pub struct ImageViewInput {
    press: Option<Press>,
    release_pending: bool,
}

impl ImageViewInput {
    pub fn invalidate(&mut self) {
        self.release_pending |= self.press.take().is_some();
    }

    pub fn handle(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
        viewport: Rect,
        available: bool,
    ) -> Option<ImageViewIntent> {
        if ctx.phase() != UiEventPhase::Target {
            return None;
        }
        if std::mem::take(&mut self.release_pending) {
            ctx.release_pointer();
        }
        if !available {
            return self.cancel(ctx);
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                if pointer.kind == PointerEventKind::Cancel || !finite(pointer.position) {
                    return self.cancel(ctx);
                }
                let position = pointer.position - viewport.min;
                match pointer.kind {
                    PointerEventKind::Down if self.press.is_some() => {
                        ctx.stop_propagation();
                        None
                    }
                    PointerEventKind::Down if contains(viewport, pointer.position) => {
                        self.press = Some(Press {
                            button: pointer.button,
                            origin: position,
                            dragging: false,
                        });
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.stop_propagation();
                        Some(ImageViewIntent::BeginPan(position))
                    }
                    PointerEventKind::Move if self.press.is_some() => {
                        let press = self.press.as_mut().unwrap();
                        press.dragging |= (position - press.origin).length_squared() >= 16.0;
                        ctx.stop_propagation();
                        press
                            .dragging
                            .then_some(ImageViewIntent::UpdatePan(position))
                    }
                    PointerEventKind::Up
                        if self
                            .press
                            .is_some_and(|press| press.button == pointer.button) =>
                    {
                        let press = self.press.take().unwrap();
                        let dragging =
                            press.dragging || (position - press.origin).length_squared() >= 16.0;
                        ctx.release_pointer();
                        ctx.stop_propagation();
                        Some(ImageViewIntent::EndPan(if dragging {
                            position
                        } else {
                            press.origin
                        }))
                    }
                    PointerEventKind::Up if self.press.is_some() => {
                        ctx.stop_propagation();
                        None
                    }
                    _ => None,
                }
            }
            UiEventKind::Wheel(wheel)
                if contains(viewport, wheel.position)
                    && finite(wheel.position)
                    && finite(wheel.delta) =>
            {
                ctx.stop_propagation();
                if wheel.delta.y == 0.0 {
                    return None;
                }
                self.release(ctx);
                Some(ImageViewIntent::ZoomAt {
                    factor: (-wheel.delta.y * 0.005).clamp(-1.4, 1.4).exp(),
                    anchor: Some(wheel.position - viewport.min),
                })
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                let intent = match key.key {
                    UiKey::Escape => {
                        self.release(ctx);
                        ImageViewIntent::CancelPan
                    }
                    UiKey::Home => ImageViewIntent::Fit,
                    UiKey::ArrowLeft => ImageViewIntent::Pan(Vec2::new(32.0, 0.0)),
                    UiKey::ArrowRight => ImageViewIntent::Pan(Vec2::new(-32.0, 0.0)),
                    UiKey::ArrowUp => ImageViewIntent::Pan(Vec2::new(0.0, 32.0)),
                    UiKey::ArrowDown => ImageViewIntent::Pan(Vec2::new(0.0, -32.0)),
                    _ => return None,
                };
                self.release(ctx);
                ctx.stop_propagation();
                Some(intent)
            }
            // EUI deliberately exposes printable keys as text, independently of platform keycodes.
            UiEventKind::Text(text) if ctx.is_focused() => {
                let intent = match text.text.as_str() {
                    "f" | "F" => ImageViewIntent::Fit,
                    "1" => ImageViewIntent::Original,
                    "+" | "=" => ImageViewIntent::ZoomAt {
                        factor: 1.25,
                        anchor: None,
                    },
                    "-" | "_" => ImageViewIntent::ZoomAt {
                        factor: 0.8,
                        anchor: None,
                    },
                    "q" | "Q" => ImageViewIntent::Rotate(-1),
                    "e" | "E" => ImageViewIntent::Rotate(1),
                    "b" | "B" => ImageViewIntent::CycleBackground,
                    _ => return None,
                };
                self.release(ctx);
                ctx.stop_propagation();
                Some(intent)
            }
            UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out => self.cancel(ctx),
            _ => None,
        }
    }

    fn release(&mut self, ctx: &mut EventContext<'_>) {
        if self.press.take().is_some() {
            ctx.release_pointer();
        }
    }

    fn cancel(&mut self, ctx: &mut EventContext<'_>) -> Option<ImageViewIntent> {
        if self.press.is_none() {
            return None;
        }
        self.release(ctx);
        ctx.stop_propagation();
        Some(ImageViewIntent::CancelPan)
    }
}

fn finite(value: Vec2) -> bool {
    value.x.is_finite() && value.y.is_finite()
}

fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.y >= rect.min.y && point.x < rect.max.x && point.y < rect.max.y
}
