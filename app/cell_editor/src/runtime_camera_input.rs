//! Narrow Input adapter for a focused runtime viewport. Devices end here;
//! the camera state receives only NavigationIntent, never keys or UI events.
use cell_3d::camera_controller::CameraControllerKind;
use eui::{PointerButton, PointerEventKind, UiEventKind, UiKey};
use input::UiInputKey;
#[cfg(test)]
use input::UiModifiers;
use math::{Rect, Vec2, camera_navigation::NavigationIntent};

#[derive(Default)]
pub(crate) struct CameraInputAdapter {
    held: [bool; 6],
    drag: Option<(PointerButton, Vec2)>,
    boost: bool,
}
impl CameraInputAdapter {
    pub fn capturing(&self) -> bool {
        self.drag.is_some()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    fn movement(&self) -> NavigationIntent {
        NavigationIntent::Move {
            axis: [
                self.held[3] as u8 as f64 - self.held[2] as u8 as f64,
                self.held[5] as u8 as f64 - self.held[4] as u8 as f64,
                self.held[0] as u8 as f64 - self.held[1] as u8 as f64,
            ],
            boost: self.boost,
        }
    }
    fn drag_intent(
        &self,
        mode: CameraControllerKind,
        button: PointerButton,
        delta: Vec2,
        bounds: Rect,
    ) -> Vec<NavigationIntent> {
        if delta == Vec2::ZERO {
            return vec![];
        }
        let delta = [delta.x as f64, delta.y as f64];
        vec![if mode == CameraControllerKind::Orbit {
            if button == PointerButton::Secondary {
                NavigationIntent::Pan {
                    delta,
                    viewport_height: bounds.height() as f64,
                }
            } else {
                NavigationIntent::Orbit { delta }
            }
        } else {
            NavigationIntent::Look { delta }
        }]
    }
    pub fn event(
        &mut self,
        kind: &UiEventKind,
        mode: CameraControllerKind,
        bounds: Rect,
        focused: bool,
        blocked: bool,
    ) -> (bool, Vec<NavigationIntent>) {
        let cancelled = matches!(kind, UiEventKind::Focus(f) if f.kind==eui::UiFocusEventKind::Out)
            || matches!(kind, UiEventKind::Pointer(p) if p.kind==PointerEventKind::Cancel)
            || matches!(kind, UiEventKind::Key(k) if k.key==UiKey::Escape)
            || matches!(kind, UiEventKind::Ime(_));
        if cancelled {
            let consume = !matches!(kind, UiEventKind::Ime(_))
                && (!blocked
                    || self.capturing()
                    || matches!(kind,UiEventKind::Pointer(p) if p.kind==PointerEventKind::Cancel));
            self.clear();
            return (consume, vec![NavigationIntent::Cancel]);
        }
        if blocked && !self.capturing() {
            let had_input = self.held.iter().any(|v| *v) || self.boost;
            self.clear();
            return (
                false,
                if had_input {
                    vec![NavigationIntent::Cancel]
                } else {
                    vec![]
                },
            );
        }
        match kind {
            UiEventKind::KeyState {
                key: UiInputKey::Character(key),
                pressed,
                repeat,
                modifiers,
            } if focused && mode != CameraControllerKind::Orbit => {
                let index = match key.to_ascii_lowercase().as_str() {
                    "w" => 0,
                    "s" => 1,
                    "a" => 2,
                    "d" => 3,
                    "q" => 4,
                    "e" => 5,
                    _ => return (false, vec![]),
                };
                if modifiers.command || modifiers.control || modifiers.alt {
                    self.clear();
                    return (false, vec![NavigationIntent::Cancel]);
                }
                // A held key from before pause/focus loss cannot restart movement on repeat.
                if *pressed && *repeat && !self.held[index] {
                    return (true, vec![]);
                }
                self.held[index] = *pressed;
                self.boost = modifiers.shift;
                (true, vec![self.movement()])
            }
            UiEventKind::Modifiers(modifiers) if focused && mode != CameraControllerKind::Orbit => {
                if modifiers.command || modifiers.control || modifiers.alt {
                    self.clear();
                    return (false, vec![NavigationIntent::Cancel]);
                }
                self.boost = modifiers.shift;
                (self.held.iter().any(|v| *v), vec![self.movement()])
            }
            UiEventKind::Pointer(p) => match p.kind {
                PointerEventKind::Down
                    if self.drag.is_none()
                        && contains(bounds, p.position)
                        && (p.button == PointerButton::Primary
                            || (mode == CameraControllerKind::Orbit
                                && p.button == PointerButton::Secondary
                                && p.modifiers.shift)) =>
                {
                    self.drag = Some((p.button, p.position));
                    (true, vec![NavigationIntent::GestureBegin])
                }
                PointerEventKind::Move if self.drag.is_some() => {
                    let (button, last) = self.drag.unwrap();
                    self.drag = Some((button, p.position));
                    (
                        true,
                        self.drag_intent(mode, button, p.position - last, bounds),
                    )
                }
                PointerEventKind::Up if self.drag.is_some_and(|(button, _)| button == p.button) => {
                    let (button, last) = self.drag.take().unwrap();
                    let mut intents = self.drag_intent(mode, button, p.position - last, bounds);
                    intents.push(NavigationIntent::GestureEnd);
                    (true, intents)
                }
                _ => (false, vec![]),
            },
            UiEventKind::Wheel(wheel)
                if mode == CameraControllerKind::Orbit && contains(bounds, wheel.position) =>
            {
                (
                    true,
                    vec![NavigationIntent::Zoom {
                        delta: wheel.delta.y as f64,
                    }],
                )
            }
            _ => (false, vec![]),
        }
    }
}

fn contains(bounds: Rect, p: Vec2) -> bool {
    p.x >= bounds.min.x && p.x < bounds.max.x && p.y >= bounds.min.y && p.y < bounds.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(pressed: bool, repeat: bool) -> UiEventKind {
        character("w", pressed, repeat)
    }
    fn character(value: &str, pressed: bool, repeat: bool) -> UiEventKind {
        UiEventKind::KeyState {
            key: UiInputKey::Character(value.into()),
            pressed,
            repeat,
            modifiers: UiModifiers::default(),
        }
    }
    #[test]
    fn vertical_keys_move_planar_and_fly_release_and_cancel_without_restarting() {
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
        for mode in [CameraControllerKind::PlanarMove, CameraControllerKind::Fly] {
            let mut adapter = CameraInputAdapter::default();
            for (value, sign) in [("q", -1.), ("E", 1.)] {
                assert_eq!(
                    adapter.event(&character(value, true, false), mode, bounds, false, false),
                    (false, vec![])
                );
                assert_eq!(
                    adapter.event(&character(value, true, false), mode, bounds, true, false),
                    (
                        true,
                        vec![NavigationIntent::Move {
                            axis: [0., sign, 0.],
                            boost: false
                        }]
                    )
                );
                assert_eq!(
                    adapter.event(&character(value, false, false), mode, bounds, true, false),
                    (
                        true,
                        vec![NavigationIntent::Move {
                            axis: [0.; 3],
                            boost: false
                        }]
                    )
                );
                adapter.event(&character(value, true, false), mode, bounds, true, false);
                assert_eq!(
                    adapter.event(&character(value, true, true), mode, bounds, true, true),
                    (false, vec![NavigationIntent::Cancel])
                );
                assert_eq!(
                    adapter.event(&character(value, true, true), mode, bounds, true, false),
                    (true, vec![])
                );
                adapter.clear();
            }
        }
        let mut adapter = CameraInputAdapter::default();
        for value in ["q", "e"] {
            assert_eq!(
                adapter.event(
                    &character(value, true, false),
                    CameraControllerKind::Orbit,
                    bounds,
                    true,
                    false
                ),
                (false, vec![])
            );
        }
    }
    #[test]
    fn movement_requires_focus_and_new_edge_after_cancel() {
        let mut adapter = CameraInputAdapter::default();
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
        assert!(
            adapter
                .event(
                    &key(true, false),
                    CameraControllerKind::Fly,
                    bounds,
                    false,
                    false
                )
                .1
                .is_empty()
        );
        assert_eq!(
            adapter
                .event(
                    &key(true, false),
                    CameraControllerKind::Fly,
                    bounds,
                    true,
                    false
                )
                .1,
            vec![NavigationIntent::Move {
                axis: [0., 0., 1.],
                boost: false
            }]
        );
        adapter.clear();
        assert!(
            adapter
                .event(
                    &key(true, true),
                    CameraControllerKind::Fly,
                    bounds,
                    true,
                    false
                )
                .1
                .is_empty()
        );
        assert!(
            adapter
                .event(
                    &key(true, false),
                    CameraControllerKind::Fly,
                    bounds,
                    true,
                    true
                )
                .1
                .is_empty()
        );
        assert_eq!(
            adapter
                .event(
                    &key(false, false),
                    CameraControllerKind::Fly,
                    bounds,
                    true,
                    false
                )
                .1,
            vec![NavigationIntent::Move {
                axis: [0.; 3],
                boost: false
            }]
        );
    }
}
