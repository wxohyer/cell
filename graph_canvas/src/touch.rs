//! Tablet anti-occlusion 4-piece interaction kit for `graph_canvas`:
//!
//! 1. **Tap-to-Connect**: tap source pin -> tap target pin to connect without drag occlusion.
//! 2. **Drag Offset Crosshair Reticle**: shifts active wire tip vertically (`56px` default)
//!    above the finger so the user's hand never blocks the target pin.
//! 3. **`42px` Large Magnetic Snap Zone + Floating Pin Name Bubble**: magnetically locks
//!    the reticle onto the closest pin within `42px` screen radius and shows a live
//!    compatibility & pin-name bubble.
//! 4. **Drop on Node Body -> Large-Button Port Picker Popup**: dropping a wire onto a node's
//!    card body opens an accessible large-button list of compatible ports on that node.

use std::collections::HashMap;

use math::{Color32, Vec2};
use serde::{Deserialize, Serialize};

use crate::camera::GraphCamera;
use crate::delegate::{ConnectDecision, GraphCommand, GraphHostDelegate};
use crate::model::{GraphNodeView, GraphPinView, NodeKey, PinDirection, PinKey};

/// Default vertical finger-offset for the tablet drag reticle (`56px` above touch point).
pub const DEFAULT_RETICLE_OFFSET_PX: f32 = 56.0;
/// Default magnetic snap radius in screen logical pixels (`42px`).
pub const DEFAULT_MAGNETIC_SNAP_RADIUS_PX: f32 = 42.0;

/// Configuration for tablet anti-occlusion wire connection aids.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabletTouchConfig {
    /// Vertical offset in logical pixels applied upward (`-Y`) during touch wire drag.
    pub reticle_offset_px: f32,
    /// Large magnetic snap radius in screen logical pixels.
    pub magnetic_snap_radius_px: f32,
    /// Enables Tap-to-Connect two-step flow.
    pub tap_to_connect_enabled: bool,
    /// Enables large-button Port Picker popup when dropping onto a node body.
    pub node_body_port_picker_enabled: bool,
}

impl Default for TabletTouchConfig {
    fn default() -> Self {
        Self {
            reticle_offset_px: DEFAULT_RETICLE_OFFSET_PX,
            magnetic_snap_radius_px: DEFAULT_MAGNETIC_SNAP_RADIUS_PX,
            tap_to_connect_enabled: true,
            node_body_port_picker_enabled: true,
        }
    }
}

/// Floating name & compatibility bubble displayed above the magnetically snapped pin.
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingPinBubble {
    pub pin: PinKey,
    pub label: String,
    pub type_tag: String,
    pub decision: ConnectDecision,
    pub screen_pos: Vec2,
}

/// One large touch-friendly port entry inside [`PortPickerPopup`].
#[derive(Clone, Debug, PartialEq)]
pub struct PortPickerCandidate {
    pub pin: PinKey,
    pub label: String,
    pub type_tag: String,
    pub color: Color32,
    pub decision: ConnectDecision,
}

/// Popup presented when a dragged wire is released on a node body instead of a specific pin.
#[derive(Clone, Debug, PartialEq)]
pub struct PortPickerPopup {
    pub source_pin: PinKey,
    pub target_node: NodeKey,
    pub node_title: String,
    pub screen_pos: Vec2,
    pub candidates: Vec<PortPickerCandidate>,
}

/// Active state of a touch-friendly wire connection gesture.
#[derive(Clone, Debug, Default)]
pub struct TabletWireInteraction {
    pub config: TabletTouchConfig,
    /// Armed source pin for Tap-to-Connect (`tap source -> tap target`).
    pub tap_armed_source: Option<PinKey>,
    /// Active drag source pin (when finger-dragging a wire).
    pub drag_source: Option<PinKey>,
    /// Current crosshair reticle position in viewport-local screen logical pixels.
    pub reticle_screen_pos: Option<Vec2>,
    /// Currently snapped pin within the `42px` magnetic hotzone.
    pub snapped_pin: Option<PinKey>,
    /// Live floating name & compatibility bubble for the snapped pin.
    pub bubble: Option<FloatingPinBubble>,
    /// Open large-button port picker popup after dropping on a node body.
    pub port_picker: Option<PortPickerPopup>,
}

impl TabletWireInteraction {
    pub fn new(config: TabletTouchConfig) -> Self {
        Self {
            config,
            ..Default::default()
        }
    }

    pub fn cancel(&mut self) {
        self.tap_armed_source = None;
        self.drag_source = None;
        self.reticle_screen_pos = None;
        self.snapped_pin = None;
        self.bubble = None;
        self.port_picker = None;
    }

    /// 1. **Tap-to-Connect**: first tap arms source pin; second tap on a compatible pin
    /// emits `GraphCommand::ConnectPins` directly to the host delegate.
    pub fn on_tap_pin(
        &mut self,
        pin: PinKey,
        delegate: &mut dyn GraphHostDelegate,
    ) -> Option<ConnectDecision> {
        if !self.config.tap_to_connect_enabled {
            return None;
        }
        self.port_picker = None;
        match self.tap_armed_source {
            None => {
                self.tap_armed_source = Some(pin);
                None
            }
            Some(source) if source == pin => {
                self.tap_armed_source = None;
                None
            }
            Some(source) => {
                let decision = delegate.can_connect(source, pin);
                if decision.is_allowed() {
                    delegate.on_command(GraphCommand::ConnectPins {
                        from: source,
                        to: pin,
                    });
                    self.tap_armed_source = None;
                } else {
                    // Re-arm on the newly tapped pin if incompatible, keeping rapid flow smooth.
                    self.tap_armed_source = Some(pin);
                }
                Some(decision)
            }
        }
    }

    /// 2 & 3. Starts a touch wire drag with vertical offset reticle (`56px` default).
    pub fn begin_touch_drag(&mut self, source: PinKey, touch_screen_pos: Vec2) {
        self.tap_armed_source = None;
        self.port_picker = None;
        self.drag_source = Some(source);
        self.reticle_screen_pos = Some(
            touch_screen_pos - Vec2::new(0.0, self.config.reticle_offset_px),
        );
        self.snapped_pin = None;
        self.bubble = None;
    }

    /// Updates touch drag position, applies `56px` vertical offset reticle, and performs
    /// `42px` magnetic snap search + floating pin-name bubble generation.
    pub fn update_touch_drag(
        &mut self,
        touch_screen_pos: Vec2,
        nodes: &[GraphNodeView],
        pin_world_positions: &HashMap<PinKey, Vec2>,
        camera: &GraphCamera,
        delegate: &dyn GraphHostDelegate,
    ) {
        let Some(source) = self.drag_source else {
            return;
        };
        if !touch_screen_pos.x.is_finite() || !touch_screen_pos.y.is_finite() {
            self.snapped_pin = None;
            self.bubble = None;
            return;
        }
        let offset = if self.config.reticle_offset_px.is_finite() {
            self.config.reticle_offset_px
        } else {
            56.0
        };
        let raw_reticle = touch_screen_pos - Vec2::new(0.0, offset);
        let snap_r = if self.config.magnetic_snap_radius_px.is_finite() {
            self.config.magnetic_snap_radius_px.max(8.0)
        } else {
            42.0
        };
        let snap_r_sq = snap_r * snap_r;

        let mut best: Option<(PinKey, &GraphPinView, Vec2, f32, ConnectDecision)> = None;
        for node in nodes {
            for pin in node.inputs.iter().chain(node.outputs.iter()) {
                if pin.key == source {
                    continue;
                }
                let Some(&world_pos) = pin_world_positions.get(&pin.key) else {
                    continue;
                };
                if !world_pos.x.is_finite() || !world_pos.y.is_finite() {
                    continue;
                }
                let pin_scr = camera.world_to_screen(world_pos);
                let dist_sq = (pin_scr - raw_reticle).length_squared();
                if !dist_sq.is_finite() || dist_sq > snap_r_sq {
                    continue;
                }
                let decision = delegate.can_connect(source, pin.key);
                let replace = match &best {
                    None => true,
                    Some((_, _, _, prev_d, prev_dec)) => {
                        (decision.is_allowed() && !prev_dec.is_allowed())
                            || (decision.is_allowed() == prev_dec.is_allowed() && dist_sq < *prev_d)
                    }
                };
                if replace {
                    best = Some((pin.key, pin, pin_scr, dist_sq, decision));
                }
            }
        }

        if let Some((pin_key, pin_view, pin_scr, _, decision)) = best {
            self.snapped_pin = Some(pin_key);
            // Magnetically lock reticle onto the snapped pin!
            self.reticle_screen_pos = Some(pin_scr);
            self.bubble = Some(FloatingPinBubble {
                pin: pin_key,
                label: pin_view.label.clone(),
                type_tag: pin_view.type_tag.clone(),
                decision,
                screen_pos: pin_scr - Vec2::new(0.0, 28.0),
            });
        } else {
            self.snapped_pin = None;
            self.reticle_screen_pos = Some(raw_reticle);
            self.bubble = None;
        }
    }

    /// 4. Ends a touch wire drag:
    /// - If magnetically snapped to a compatible pin -> connects immediately.
    /// - Else if reticle lands on a node body -> opens large-button [`PortPickerPopup`].
    pub fn end_touch_drag(
        &mut self,
        nodes: &[GraphNodeView],
        camera: &GraphCamera,
        delegate: &mut dyn GraphHostDelegate,
    ) {
        let Some(source) = self.drag_source.take() else {
            return;
        };
        let reticle = self.reticle_screen_pos.take();
        let snapped = self.snapped_pin.take();
        self.bubble = None;

        if let Some(target_pin) = snapped {
            if delegate.can_connect(source, target_pin).is_allowed() {
                delegate.on_command(GraphCommand::ConnectPins {
                    from: source,
                    to: target_pin,
                });
                return;
            }
        }

        // Check if released over a node body -> open large-button Port Picker Popup!
        if self.config.node_body_port_picker_enabled
            && let Some(reticle_scr) = reticle
        {
            let world_pt = camera.screen_to_world(reticle_scr);
            if let Some(node) = nodes.iter().rev().find(|n| {
                let r = n.world_rect();
                world_pt.x >= r.min.x
                    && world_pt.x <= r.max.x
                    && world_pt.y >= r.min.y
                    && world_pt.y <= r.max.y
            }) {
                let mut candidates = Vec::new();
                for pin in node.inputs.iter().chain(node.outputs.iter()) {
                    if pin.key == source {
                        continue;
                    }
                    let decision = delegate.can_connect(source, pin.key);
                    if decision.is_allowed() {
                        candidates.push(PortPickerCandidate {
                            pin: pin.key,
                            label: format!(
                                "{} {}",
                                match pin.direction {
                                    PinDirection::Input => "→",
                                    PinDirection::Output => "←",
                                },
                                pin.label
                            ),
                            type_tag: pin.type_tag.clone(),
                            color: pin.color,
                            decision,
                        });
                    }
                }
                if !candidates.is_empty() {
                    self.port_picker = Some(PortPickerPopup {
                        source_pin: source,
                        target_node: node.key,
                        node_title: node.title.clone(),
                        screen_pos: reticle_scr,
                        candidates,
                    });
                }
            }
        }
    }

    /// 确认大按钮端口弹窗选择：提交前重新执行 `delegate.can_connect()` 复核，避免弹窗期间图变更提交非法连接。
    pub fn pick_port_from_popup(
        &mut self,
        chosen_pin: PinKey,
        delegate: &mut dyn GraphHostDelegate,
    ) -> bool {
        let Some(popup) = self.port_picker.take() else {
            return false;
        };
        if popup.candidates.iter().any(|c| c.pin == chosen_pin)
            && delegate.can_connect(popup.source_pin, chosen_pin).is_allowed()
        {
            delegate.on_command(GraphCommand::ConnectPins {
                from: popup.source_pin,
                to: chosen_pin,
            });
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PinShape;

    struct DummyDelegate {
        connected: Vec<(PinKey, PinKey)>,
    }

    impl GraphHostDelegate for DummyDelegate {
        fn can_connect(&self, from: PinKey, to: PinKey) -> ConnectDecision {
            if from != to && to.0 % 2 == 0 {
                ConnectDecision::Allow
            } else {
                ConnectDecision::Reject {
                    reason: "Type mismatch".into(),
                }
            }
        }

        fn on_command(&mut self, command: GraphCommand) {
            if let GraphCommand::ConnectPins { from, to } = command {
                self.connected.push((from, to));
            }
        }
    }

    fn make_target_node() -> GraphNodeView {
        GraphNodeView {
            key: NodeKey(2),
            title: "Target Node".into(),
            subtitle: None,
            category: "Test".into(),
            position: Vec2::new(200.0, 100.0),
            size: Vec2::new(180.0, 120.0),
            header_color: Color32::from_rgb(80, 140, 220),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![GraphPinView {
                key: PinKey(20),
                node: NodeKey(2),
                direction: PinDirection::Input,
                label: "Color".into(),
                type_tag: "rgba".into(),
                color: Color32::from_rgb(240, 190, 60),
                shape: PinShape::Circle,
                connected: false,
                has_inline_slot: false,
                local_offset: None,
            }],
            outputs: vec![],
        }
    }

    #[test]
    fn tablet_four_piece_anti_occlusion_kit_works_end_to_end() {
        let mut touch = TabletWireInteraction::default();
        let mut delegate = DummyDelegate {
            connected: Vec::new(),
        };

        // 1. Tap-to-Connect
        assert!(touch.on_tap_pin(PinKey(1), &mut delegate).is_none());
        assert_eq!(touch.tap_armed_source, Some(PinKey(1)));
        let dec = touch.on_tap_pin(PinKey(20), &mut delegate).unwrap();
        assert!(dec.is_allowed());
        assert_eq!(delegate.connected, vec![(PinKey(1), PinKey(20))]);

        // 2 & 3. 56px vertical offset reticle + 42px magnetic snap + floating pin name bubble
        let cam = GraphCamera::default();
        let node = make_target_node();
        let mut pin_pos = HashMap::new();
        pin_pos.insert(PinKey(20), Vec2::new(208.0, 152.0));

        touch.begin_touch_drag(PinKey(1), Vec2::new(225.0, 225.0));
        // Reticle starts at (225, 225 - 56 = 169), within 42px of (208, 152)!
        touch.update_touch_drag(
            Vec2::new(225.0, 225.0),
            &[node.clone()],
            &pin_pos,
            &cam,
            &delegate,
        );
        assert_eq!(touch.snapped_pin, Some(PinKey(20)));
        assert_eq!(touch.reticle_screen_pos, Some(Vec2::new(208.0, 152.0)));
        assert_eq!(touch.bubble.as_ref().unwrap().label, "Color");

        // 4. Drop onto node body far from pin (> 42px away) -> opens large-button Port Picker Popup!
        touch.update_touch_drag(
            Vec2::new(340.0, 220.0), // reticle at (340, 164) inside node [200..380, 100..220], > 130px from pin
            &[node.clone()],
            &pin_pos,
            &cam,
            &delegate,
        );
        assert!(touch.snapped_pin.is_none());
        touch.end_touch_drag(&[node], &cam, &mut delegate);
        let popup = touch.port_picker.as_ref().expect("must open port picker popup");
        assert_eq!(popup.target_node, NodeKey(2));
        assert_eq!(popup.candidates.len(), 1);
        assert!(touch.pick_port_from_popup(PinKey(20), &mut delegate));
        assert_eq!(delegate.connected.len(), 2);
    }

    #[test]
    fn port_picker_revalidates_can_connect_and_nan_touch_is_ignored() {
        struct ToggleDelegate {
            allow: bool,
            connected: Vec<(PinKey, PinKey)>,
        }
        impl GraphHostDelegate for ToggleDelegate {
            fn can_connect(&self, _from: PinKey, _to: PinKey) -> ConnectDecision {
                if self.allow {
                    ConnectDecision::Allow
                } else {
                    ConnectDecision::Reject {
                        reason: "图拓扑已变更".into(),
                    }
                }
            }
            fn on_command(&mut self, command: GraphCommand) {
                if let GraphCommand::ConnectPins { from, to } = command {
                    self.connected.push((from, to));
                }
            }
        }

        let mut touch = TabletWireInteraction::default();
        let mut delegate = ToggleDelegate {
            allow: true,
            connected: Vec::new(),
        };
        let cam = GraphCamera::default();
        let node = make_target_node();
        let mut pin_pos = HashMap::new();
        pin_pos.insert(PinKey(20), Vec2::new(208.0, 152.0));

        // NaN 触点不得产生非法准星或误吸附。
        touch.begin_touch_drag(PinKey(1), Vec2::new(225.0, 225.0));
        touch.update_touch_drag(
            Vec2::new(f32::NAN, 225.0),
            &[node.clone()],
            &pin_pos,
            &cam,
            &delegate,
        );
        assert!(touch.snapped_pin.is_none());

        // 拖到节点主体弹出端口选择，随后图状态变为不兼容，确认按钮必须被拒绝。
        touch.update_touch_drag(
            Vec2::new(340.0, 220.0),
            &[node.clone()],
            &pin_pos,
            &cam,
            &delegate,
        );
        touch.end_touch_drag(&[node], &cam, &mut delegate);
        assert!(touch.port_picker.is_some());

        delegate.allow = false;
        assert!(
            !touch.pick_port_from_popup(PinKey(20), &mut delegate),
            "弹窗期间图变为不兼容后，必须拒绝提交 ConnectPins"
        );
        assert!(delegate.connected.is_empty());
    }
}
