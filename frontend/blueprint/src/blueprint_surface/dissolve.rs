//! Transient, non-interactive copies of removed nodes. No document or history writes.
use super::*;
use crate::pin_effects::DissolveConfig;

const MAX_GHOSTS: usize = 8;
const MAX_WIRES: usize = 32;
const MAX_PARTICLES: usize = 3200;

#[derive(Default)]
pub(super) struct Dissolves {
    ghosts: Vec<Ghost>,
    wires: Vec<RetractingWire>,
    looping: bool,
}

struct Ghost {
    node: BlueprintNode,
    icon: Option<eui::IconRef>,
    title: Option<String>,
    elapsed: f32,
}

impl State {
    pub(super) fn observe_removed_nodes(
        &mut self,
        next: &BlueprintEditor,
        context: BlueprintEditContext,
    ) {
        // A pending command can retire the edit lease while the old graph is still
        // displayed. Compare presentation identities independently of write access.
        let previous = self.pin_effects.displayed_graph.replace(context.view_key());
        if self.read_only || previous != Some(context.view_key()) {
            self.pin_effects.dissolve = Dissolves::default();
            return;
        }
        let Some(old) = &self.author.document else {
            return;
        };
        let fx = &mut self.pin_effects.dissolve;
        fx.ghosts.retain(|g| next.node(g.node.id).is_none());
        if old.nodes.len() <= next.nodes.len() {
            return;
        }
        let live: BTreeSet<_> = next.nodes.iter().map(|n| n.id).collect();
        let mut removed = Vec::new();
        for node in old.nodes.iter().rev() {
            if live.contains(&node.id)
                || !crate::organization_view::node_visible(old, self.org.group_scope, node.id)
            {
                continue;
            }
            if let Some(g) = self.viewport.geometry.as_ref() {
                let pos = g.origin + node.position * g.scale;
                if !rects_overlap(Rect::from_min_max(pos, pos + node.size * g.scale), g.bounds) {
                    continue;
                }
            }
            removed.push(Ghost {
                node: node.clone(),
                icon: self.input_event_icon(node.id).cloned(),
                title: self.variable_access_title(node).map(str::to_owned),
                elapsed: 0.,
            });
            if removed.len() == MAX_GHOSTS {
                break;
            }
        }
        // 删除节点时，同步让与存活节点相连的连线从被删节点一端执行 0.5s 收回淡出动画。
        let mut removed_wires = Vec::new();
        if !removed.is_empty()
            && let Some(g) = self.viewport.geometry.as_ref()
        {
            let scope = self.org.group_scope;
            for edge in &old.connections {
                let from_removed = !live.contains(&edge.from_node);
                let to_removed = !live.contains(&edge.to_node);
                if from_removed == to_removed {
                    continue;
                }
                let (Some(from), Some(to)) = (old.node(edge.from_node), old.node(edge.to_node))
                else {
                    continue;
                };
                let (Some(start), Some(end)) = (
                    BlueprintPaint::pin_screen_position(
                        from,
                        from.position,
                        edge.from_pin,
                        g.origin,
                        g.scale,
                    ),
                    BlueprintPaint::pin_screen_position(
                        to,
                        to.position,
                        edge.to_pin,
                        g.origin,
                        g.scale,
                    ),
                ) else {
                    continue;
                };
                let Some((start, end)) = crate::organization_view::wire_endpoints(
                    old, scope, edge, start, end, g.origin, g.scale,
                ) else {
                    continue;
                };
                let route = crate::organization_view::route_for_edge(old, edge)
                    .filter(|_| crate::organization_view::edge_inside_scope(old, scope, edge));
                let paths =
                    crate::organization_view::wire_paths(start, end, route, g.origin, g.scale);
                if paths.is_empty() {
                    continue;
                }
                let data_type = from
                    .pin(edge.from_pin)
                    .map(|p| p.data_type)
                    .unwrap_or(blueprint_editor::PinType::Any);
                removed_wires.push(RetractingWire {
                    context,
                    paths,
                    data_type,
                    origin: g.origin,
                    scale: g.scale,
                    bounds: g.bounds,
                    retract_from_start: from_removed,
                    elapsed: 0.,
                });
                if removed_wires.len() == MAX_WIRES {
                    break;
                }
            }
        }
        let fx = &mut self.pin_effects.dissolve;
        fx.ghosts.truncate(MAX_GHOSTS - removed.len());
        fx.ghosts.extend(removed.into_iter().rev());
        if !removed_wires.is_empty() {
            fx.wires
                .truncate(MAX_WIRES.saturating_sub(removed_wires.len()));
            fx.wires.extend(removed_wires);
        }
    }
}

impl BlueprintViews {
    /// Loop a presentation-only deletion on a read-only sample canvas.
    pub fn set_dissolve_preview(&self, target: Option<NodeId>) {
        let mut s = self.state.borrow_mut();
        if !s.read_only {
            return;
        }
        let fx = target.and_then(|id| {
            let node = s.author.document.as_ref()?.node(id)?.clone();
            Some(Ghost {
                title: s.variable_access_title(&node).map(str::to_owned),
                node,
                icon: s.input_event_icon(id).cloned(),
                elapsed: -0.32,
            })
        });
        s.pin_effects.dissolve = Dissolves {
            looping: fx.is_some(),
            ghosts: fx.into_iter().collect(),
            wires: Vec::new(),
        };
        s.pin_effects.epoch = s.pin_effects.epoch.wrapping_add(1);
    }
}

impl Dissolves {
    pub(super) fn preview(&self) -> Option<NodeId> {
        self.ghosts
            .first()
            .filter(|_| self.looping)
            .map(|g| g.node.id)
    }
    pub(super) fn active(&self) -> bool {
        !self.ghosts.is_empty() || !self.wires.is_empty()
    }
    pub(super) fn advance(&mut self, delta: f32, theme: eui::MotionTheme, duration: f32) -> bool {
        if !self.active() {
            return false;
        }
        if !theme.enabled || theme.reduced_motion {
            *self = Self::default();
            return true;
        }
        let step = if delta.is_finite() {
            delta.clamp(0., 0.1)
        } else {
            0.
        };
        self.ghosts.retain_mut(|g| {
            g.elapsed += step;
            if self.looping && g.elapsed > duration + 0.35 {
                g.elapsed = -0.42
            }
            self.looping || g.elapsed < duration
        });
        self.wires.retain_mut(|w| {
            w.elapsed += step;
            w.elapsed < RetractingWire::DURATION
        });
        true
    }

    pub(super) fn draw(
        &self,
        r: &mut Renderer,
        viewport: Rect,
        origin: Vec2,
        scale: f32,
        c: DissolveConfig,
    ) {
        if !self.active() {
            return;
        }
        for wire in &self.wires {
            if (wire.origin - origin).length_squared() >= 1.0
                || (wire.scale - scale).abs() >= 0.001
            {
                continue;
            }
            let opacity = wire.opacity();
            for path in wire.retracted_paths() {
                BlueprintPaint::draw_wire_polyline(r, &path, wire.data_type, opacity);
            }
        }
        if self.ghosts.is_empty() {
            return;
        }
        let count = (c.particles as usize).min(MAX_PARTICLES / self.ghosts.len());
        for g in &self.ghosts {
            let t = (g.elapsed / c.duration).max(0.);
            if t >= 1. {
                continue;
            }
            let p = origin + g.node.position * scale;
            let (p, size) = if BlueprintPaint::is_get(&g.node) {
                let rect = BlueprintPaint::get_rect(&g.node, g.title.as_deref(), p, scale);
                (rect.min, rect.size())
            } else {
                (p, BlueprintPaint::compact_size(&g.node).unwrap_or(g.node.size) * scale)
            };
            let reverse = c.drift < 0.;
            let sign = if reverse { -1. } else { 1. };
            let edge = |u: f32| p.x + size.x * (if reverse { u } else { 1. - u });
            const SWEEP: f32 = 0.57;
            let sweep = (t / SWEEP).min(1.);
            let cut = edge(sweep);
            if sweep < 1. {
                let mut clip = viewport;
                if sweep > 0. {
                    if reverse {
                        clip.min.x = clip.min.x.max(cut)
                    } else {
                        clip.max.x = clip.max.x.min(cut)
                    }
                }
                if clip.max.x > clip.min.x {
                    r.push_clip(clip);
                    BlueprintPaint::draw_node_with_pin_state_and_header(
                        r,
                        &BTreeSet::new(),
                        viewport,
                        &g.node,
                        false,
                        g.node.position,
                        (origin, scale),
                        crate::blueprint_paint::NodeHeader {
                            icon: g.icon.as_ref(),
                            title: g.title.as_deref(),
                        },
                    );
                    r.pop_clip();
                }
            }
            if t <= 0. {
                continue;
            }
            // A broken incandescent seam followed by violet embers and cold ash.
            if sweep < 1. {
                for i in 0..40 {
                    let h = size.y / 40.;
                    let y = p.y + (i as f32 + 0.5) * h;
                    let width = scale * (2. + noise(i * 29) * 9.);
                    let center = Vec2::new(cut - sign * width * 0.3, y);
                    for (w, col) in [
                        (
                            width * 2.,
                            Color32::from_rgb(164, 76, 255).with_alpha((65. * c.glow) as u8),
                        ),
                        (
                            width * 0.45,
                            Color32::from_rgb(255, 201, 128).with_alpha((210. * c.glow) as u8),
                        ),
                    ] {
                        r.draw_rect(
                            Rect::from_center_size(center, Vec2::new(w, h + 0.4)),
                            Some(col),
                            None,
                        );
                    }
                }
            }
            let tint = crate::blueprint_paint::template_color(g.node.template, g.node.enabled);
            for i in 0..count {
                let random = |channel: u32| noise(i as u32 * 13 + channel);
                let u = random(1);
                let v = random(2);
                let age = t - u * SWEEP;
                let life = (1. - SWEEP) * (0.54 + random(3) * 0.46);
                if age < 0. || age >= life {
                    continue;
                }
                let a = age / life;
                let wind = a * (1.7 - 0.7 * a);
                let curl = c.turbulence * a * (1. - 0.55 * a);
                let phase = random(4) * std::f32::consts::TAU + a * 5.;
                let (sin, cos) = phase.sin_cos();
                let offset = Vec2::new(
                    c.drift * wind * (0.34 + random(5) * 0.95) + sin * curl,
                    -c.lift * a * (0.25 + random(6)) + curl * (cos + random(7) * 3. - 1.5),
                );
                let pos = Vec2::new(edge(u), p.y + size.y * v) + offset * scale;
                let radius = scale * c.size * (0.24 + random(8)) * (1. - a * a);
                let alpha = (255. * (1. - a * a)) as u8;
                let hot = random(9);
                let color = if hot > 0.87 {
                    Color32::from_rgb(255, 197, 103)
                } else if hot > 0.67 {
                    Color32::from_rgb(214, 172, 255)
                } else if hot > 0.41 {
                    Color32::from_rgb(145, 96, 221)
                } else {
                    tint
                };
                if hot > 0.87 && c.glow > 0. {
                    BlueprintPaint::draw_pin_glow(
                        r,
                        Rect::from_center_size(pos, Vec2::splat(radius * 1.6)),
                        radius * 0.8,
                        color,
                        radius * 0.4,
                        c.glow * (1. - a),
                    );
                    let trail = offset * (scale * 0.065);
                    if trail.length_squared() > 0.25 {
                        let normal =
                            Vec2::new(-trail.y, trail.x) * (radius * 0.28 / trail.length());
                        r.draw_polygon(
                            &[pos + normal, pos - normal, pos - trail],
                            Some(color.with_alpha((alpha as f32 * c.glow * 0.55) as u8)),
                            None,
                        );
                    }
                }
                let x = Vec2::new(cos, sin) * radius;
                let y = Vec2::new(-sin, cos) * radius * (0.35 + random(10) * 0.6);
                r.draw_polygon(
                    &[pos + x, pos + y, pos - x * 0.62, pos - y],
                    Some(color.with_alpha(alpha)),
                    None,
                );
            }
        }
    }
}

// Stable seeds keep trajectories continuous across repaint, zoom and scrubbing.
fn noise(mut x: u32) -> f32 {
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32
}
