use super::Scene;
use cloth_lab::{
    clock::{Clock, STEP, STEP_SECONDS},
    sim::{AIRBAG_MAX_TARGET, AIRBAG_MIN_TARGET, CapsulePose, Fabric, Preset, Simulation},
    view::View,
};
use glam::{Vec2, Vec3};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

struct Grab {
    vertex: usize,
    plane_point: Vec3,
    normal: Vec3,
    offset: Vec3,
}

struct Lab {
    sim: Simulation,
    window: Option<Arc<Window>>,
    view: Option<View>,
    clock: Clock,
    last_frame: Instant,
    next_frame: Instant,
    last_title: Instant,
    cursor: Option<Vec2>,
    orbiting: bool,
    grab: Option<Grab>,
    paused: bool,
    occluded: bool,
    needs_redraw: bool,
    single_step: bool,
    ticks: u64,
    frames: usize,
    max_frames: Option<usize>,
    failure: Option<String>,
    prefer_gpu: bool,
    gpu_active: bool,
    gpu_failed: bool,
    submitted_gpu_ticks: u64,
    unsubmitted_gpu_ticks: u64,
}

impl Lab {
    fn new(scene: Scene, max_frames: Option<usize>, prefer_gpu: bool) -> Self {
        let now = Instant::now();
        Self {
            sim: scene.simulation(),
            window: None,
            view: None,
            clock: Clock::default(),
            last_frame: now,
            next_frame: now,
            last_title: now,
            cursor: None,
            orbiting: false,
            grab: None,
            paused: false,
            occluded: false,
            needs_redraw: true,
            single_step: false,
            ticks: 0,
            frames: 0,
            max_frames,
            failure: None,
            prefer_gpu,
            gpu_active: false,
            gpu_failed: false,
            submitted_gpu_ticks: 0,
            unsubmitted_gpu_ticks: 0,
        }
    }

    fn end_drag(&mut self) {
        self.grab = None;
        self.orbiting = false;
        self.sim.set_grab(None);
    }

    fn switch_scene(&mut self, preset: Preset) {
        self.end_drag();
        self.sim = Simulation::with_fabric(preset, self.sim.fabric());
        if let Some(view) = &mut self.view {
            view.reset_camera(preset);
        }
        self.sim_clock_reset();
    }

    /// A solver change starts the preset again. No stale CPU pose is offered
    /// as a live GPU snapshot, and no snapshot/readback is needed to switch.
    fn refresh_backend(&mut self) {
        self.gpu_active = false;
        self.gpu_failed = false;
        if let Some(view) = &mut self.view {
            view.clear_live_gpu();
            if self.prefer_gpu && self.sim.preset() == Preset::Drape {
                match view.begin_live_gpu(&self.sim) {
                    Ok(()) => self.gpu_active = true,
                    Err(error) => {
                        self.gpu_failed = true;
                        eprintln!("cloth_lab: live GPU could not start; using CPU: {error}");
                    }
                }
            }
        }
    }

    fn sim_clock_reset(&mut self) {
        self.clock = Clock::default();
        self.last_frame = Instant::now();
        self.ticks = 0;
        self.single_step = false;
        self.refresh_backend();
        self.needs_redraw = true;
    }

    fn update_title(&mut self, now: Instant) {
        self.last_title = now;
        if let Some(window) = &self.window {
            let name = match self.sim.preset() {
                Preset::Drape => match self.sim.fabric() {
                    Fabric::Satin => "01 布料覆球 / 缎面参数",
                    Fabric::Cotton => "01 布料覆球 / 棉布参数",
                },
                Preset::Jelly if self.sim.jelly_platen_y().is_some() => "02 果冻压缩 / 周期回弹",
                Preset::Jelly => "02 果冻落地",
                Preset::Fold if self.sim.self_contact_enabled() => "03 折布 / 自碰撞开",
                Preset::Fold => "03 折布 / 自碰撞关",
                Preset::Airbag => "04 气囊 / ↑↓ 调目标",
                Preset::Coupled if self.sim.coupling_enabled() => "05 果冻落布 / 双向接触开",
                Preset::Coupled => "05 果冻落布 / 双向接触关",
                Preset::Sewn if self.sim.collider_enabled() => "06 缝合布帘 / 胶囊接触开",
                Preset::Sewn => "06 缝合布帘 / 胶囊接触关",
            };
            let mode = if self.paused { "暂停" } else { "运行" };
            let mut extra = self
                .sim
                .volume_ratio()
                .map(|ratio| format!(" · 体积 {:.1}%", ratio * 100.0))
                .unwrap_or_default();
            if let (Some(y), Some((height, min_tet))) =
                (self.sim.jelly_platen_y(), self.sim.jelly_press_metrics())
            {
                extra.push_str(&format!(
                    " · 压板 {:.2}m · 高 {:.2}m · 最小单元 {:.0}% · 回滚 {}",
                    y,
                    height,
                    min_tet * 100.0,
                    self.sim.rollbacks()
                ));
            }
            if let Some(target) = self.sim.pressure_target() {
                extra.push_str(&format!(" · 充气目标 {:.0}%", target * 100.0));
            }
            if self.sim.preset() == Preset::Sewn {
                extra.push_str(if self.sim.self_contact_enabled() {
                    " · 层间接触开"
                } else {
                    " · 层间接触关"
                });
            }
            let backend = if self.gpu_active {
                "GPU XPBD · 不支持抓取"
            } else if self.gpu_failed {
                "CPU XPBD · GPU 不可用"
            } else {
                "CPU XPBD"
            };
            window.set_title(&format!(
                "Cell · Cloth Lab | {name} · {mode} · {backend} · t={:.2}s{extra} | 1–6 场景 · Space 暂停 · N 单步 · R 重置 · H 接触 · J 胶囊 · G GPU · V 压板",
                self.ticks as f64 / 60.0
            ));
        }
    }

    fn begin_grab(&mut self) {
        if self.gpu_active {
            return;
        }
        let (Some(cursor), Some(view)) = (self.cursor, &self.view) else {
            return;
        };
        let (origin, direction) = view.screen_ray(cursor.x, cursor.y);
        if let Some((vertex, hit)) = closest_vertex(&self.sim, origin, direction) {
            let point = self.sim.positions[vertex];
            self.grab = Some(Grab {
                vertex,
                plane_point: hit,
                normal: direction,
                offset: point - hit,
            });
            self.sim.set_grab(Some((vertex, point)));
        }
    }

    fn cursor_moved(&mut self, new: Vec2) {
        let previous = self.cursor.replace(new);
        if self.orbiting {
            if let (Some(old), Some(view)) = (previous, self.view.as_mut()) {
                let delta = new - old;
                view.orbit(delta.x, delta.y);
            }
            self.needs_redraw = true;
        } else if let (Some(grab), Some(view)) = (&self.grab, &self.view) {
            let (origin, dir) = view.screen_ray(new.x, new.y);
            let forward = dir.dot(grab.normal);
            if forward > 0.001 {
                let t = (grab.plane_point - origin).dot(grab.normal) / forward;
                if t > 0.0 {
                    self.sim
                        .set_grab(Some((grab.vertex, origin + dir * t + grab.offset)));
                }
            }
        }
    }

    fn key(&mut self, code: KeyCode, event_loop: &ActiveEventLoop) {
        match code {
            KeyCode::Digit1 => self.switch_scene(Preset::Drape),
            KeyCode::Digit2 => self.switch_scene(Preset::Jelly),
            KeyCode::Digit3 => self.switch_scene(Preset::Fold),
            KeyCode::Digit4 => self.switch_scene(Preset::Airbag),
            KeyCode::Digit5 => self.switch_scene(Preset::Coupled),
            KeyCode::Digit6 => self.switch_scene(Preset::Sewn),
            KeyCode::KeyV if self.sim.preset() == Preset::Jelly => {
                self.end_drag();
                self.sim
                    .set_jelly_press_enabled(self.sim.jelly_platen_y().is_none());
                self.sim_clock_reset();
            }
            KeyCode::KeyJ if self.sim.preset() == Preset::Sewn => {
                self.end_drag();
                self.sim.set_collider_enabled(!self.sim.collider_enabled());
                self.sim.reset();
                self.sim_clock_reset();
            }
            KeyCode::ArrowUp | KeyCode::ArrowDown if self.sim.preset() == Preset::Airbag => {
                if let Some(target) = self.sim.pressure_target() {
                    let delta = if code == KeyCode::ArrowUp {
                        0.05
                    } else {
                        -0.05
                    };
                    let new = (target + delta).clamp(AIRBAG_MIN_TARGET, AIRBAG_MAX_TARGET);
                    self.sim.set_pressure_target(new);
                }
            }
            KeyCode::KeyG if self.sim.preset() == Preset::Drape => {
                self.end_drag();
                self.prefer_gpu = !self.prefer_gpu;
                self.sim.reset();
                self.sim_clock_reset();
            }
            KeyCode::KeyH
                if matches!(
                    self.sim.preset(),
                    Preset::Fold | Preset::Coupled | Preset::Sewn
                ) =>
            {
                let collider = self.sim.collider_enabled();
                self.end_drag();
                self.sim = Simulation::with_self_contact(
                    self.sim.preset(),
                    self.sim.fabric(),
                    !self.sim.self_contact_enabled() && !self.sim.coupling_enabled(),
                );
                self.sim.set_collider_enabled(collider);
                self.sim_clock_reset();
            }
            KeyCode::Space => {
                self.paused = !self.paused;
                self.clock.clear_fraction();
                self.last_frame = Instant::now();
            }
            KeyCode::KeyN if self.paused => self.single_step = true,
            KeyCode::KeyR => {
                self.end_drag();
                self.sim.reset();
                self.sim_clock_reset();
            }
            KeyCode::KeyM
                if matches!(
                    self.sim.preset(),
                    Preset::Drape | Preset::Fold | Preset::Coupled | Preset::Sewn
                ) =>
            {
                self.end_drag();
                let collider = self.sim.collider_enabled();
                self.sim = Simulation::with_self_contact(
                    self.sim.preset(),
                    match self.sim.fabric() {
                        Fabric::Satin => Fabric::Cotton,
                        Fabric::Cotton => Fabric::Satin,
                    },
                    self.sim.self_contact_enabled() || self.sim.coupling_enabled(),
                );
                self.sim.set_collider_enabled(collider);
                self.sim_clock_reset();
            }
            KeyCode::KeyC => {
                if let Some(view) = self.view.as_mut() {
                    view.reset_camera(self.sim.preset());
                }
            }
            KeyCode::Escape => event_loop.exit(),
            _ => return,
        }
        self.update_title(Instant::now());
        self.needs_redraw = true;
    }
}

fn closest_vertex(sim: &Simulation, origin: Vec3, dir: Vec3) -> Option<(usize, Vec3)> {
    let mut best_t = f32::INFINITY;
    let mut best = None;
    for [a, b, c] in sim.triangles.iter().copied() {
        let ids = [a as usize, b as usize, c as usize];
        let [a, b, c] = ids.map(|i| sim.positions[i]);
        if let Some(t) = ray_triangle(origin, dir, a, b, c)
            && t < best_t
        {
            let hit = origin + dir * t;
            let vertex = ids
                .into_iter()
                .filter(|&v| !sim.is_pinned(v))
                .min_by(|&i, &j| {
                    sim.positions[i]
                        .distance_squared(hit)
                        .total_cmp(&sim.positions[j].distance_squared(hit))
                });
            best_t = t;
            best = vertex.map(|index| (index, hit));
        }
    }
    // Do not select geometry behind the visible floor or the backdrop sphere.
    if sim.preset() == Preset::Drape {
        let oc = origin - cloth_lab::sim::SPHERE_CENTER;
        let b = oc.dot(dir);
        let q = b * b - (oc.length_squared() - cloth_lab::sim::SPHERE_RADIUS.powi(2));
        if q >= 0.0 {
            let t = -b - q.sqrt();
            if t > 0.0 && t < best_t {
                return None;
            }
        }
    }
    if let Some(pose) = sim.capsule_pose()
        && ray_capsule(origin, dir, pose).is_some_and(|t| t < best_t)
    {
        return None;
    }
    if dir.y.abs() > 1e-5 {
        let t = (cloth_lab::sim::FLOOR_Y - origin.y) / dir.y;
        if t > 0.0 && t < best_t {
            return None;
        }
    }
    best
}

// The visible capsule occludes picking even while its physics is disabled.
fn ray_capsule(origin: Vec3, dir: Vec3, pose: CapsulePose) -> Option<f32> {
    let o = origin - pose.center;
    let r2 = pose.radius * pose.radius;
    let a = dir.x * dir.x + dir.z * dir.z;
    let b = o.x * dir.x + o.z * dir.z;
    let c = o.x * o.x + o.z * o.z - r2;
    let disc = b * b - a * c;
    let mut nearest = f32::INFINITY;
    if a > 1e-10 && disc >= 0.0 {
        let root = disc.sqrt();
        for t in [(-b - root) / a, (-b + root) / a] {
            if t > 1e-5 && (o.y + t * dir.y).abs() <= pose.half_segment {
                nearest = nearest.min(t);
            }
        }
    }
    for y in [-pose.half_segment, pose.half_segment] {
        let cap = o - Vec3::Y * y;
        let b = cap.dot(dir);
        let q = b * b - cap.length_squared() + r2;
        if q >= 0.0 {
            let root = q.sqrt();
            for t in [-b - root, -b + root] {
                if t > 1e-5 && (o.y + t * dir.y - y) * y >= 0.0 {
                    nearest = nearest.min(t);
                }
            }
        }
    }
    nearest.is_finite().then_some(nearest)
}

fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let ab = b - a;
    let ac = c - a;
    let p = dir.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-7 {
        return None;
    }
    let q = origin - a;
    let u = q.dot(p) / det;
    let r = q.cross(ab);
    let v = dir.dot(r) / det;
    let t = ac.dot(r) / det;
    (t > 1e-5 && u >= 0.0 && v >= 0.0 && u + v <= 1.0).then_some(t)
}

impl ApplicationHandler for Lab {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Cell · Cloth Lab")
            .with_inner_size(winit::dpi::LogicalSize::new(1120.0, 720.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(480.0, 360.0));
        let setup = event_loop
            .create_window(attrs)
            .map(Arc::new)
            .map_err(|e| e.to_string())
            .and_then(|window| {
                pollster::block_on(View::new(window.clone())).map(|view| (window, view))
            });
        match setup {
            Ok((window, mut view)) => {
                view.reset_camera(self.sim.preset());
                self.window = Some(window);
                self.view = Some(view);
                self.occluded = false;
                // No CPU snapshot of live GPU state survives device recreation.
                if self.prefer_gpu && self.sim.preset() == Preset::Drape {
                    self.sim.reset();
                    self.sim_clock_reset();
                }
                let now = Instant::now();
                self.last_frame = now;
                self.next_frame = now;
                self.needs_redraw = true;
                self.update_title(now);
            }
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.end_drag();
        self.view = None;
        self.window = None;
        self.gpu_active = false;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_none_or(|w| w.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Focused(false) => self.end_drag(),
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                self.clock.clear_fraction();
                if occluded {
                    self.end_drag();
                } else {
                    self.last_frame = Instant::now();
                    self.needs_redraw = true;
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(view) = self.view.as_mut() {
                    view.resize(size);
                }
                self.needs_redraw = true;
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key(code, event_loop);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_moved(Vec2::new(position.x as f32, position.y as f32));
            }
            WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                (MouseButton::Left, ElementState::Pressed) if !self.orbiting => self.begin_grab(),
                (MouseButton::Left, ElementState::Released) => {
                    self.grab = None;
                    self.sim.set_grab(None);
                }
                (MouseButton::Right, ElementState::Pressed) => {
                    self.end_drag();
                    self.orbiting = true;
                }
                (MouseButton::Right, ElementState::Released) => self.orbiting = false,
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
                };
                if let Some(view) = self.view.as_mut() {
                    view.zoom(lines);
                }
                self.needs_redraw = true;
            }
            WindowEvent::RedrawRequested if !self.occluded => {
                let now = Instant::now();
                let elapsed = now.saturating_duration_since(self.last_frame);
                self.last_frame = now;
                self.next_frame = now + STEP;
                self.needs_redraw = false;
                let steps = if self.paused {
                    u32::from(std::mem::take(&mut self.single_step))
                } else {
                    self.clock.update(elapsed)
                };
                if self.gpu_active {
                    if let Some(view) = self.view.as_mut() {
                        match view.draw_live_gpu(&self.sim, steps) {
                            Ok(submitted) if submitted <= steps => {
                                self.ticks += u64::from(submitted);
                                self.submitted_gpu_ticks += u64::from(submitted);
                                self.unsubmitted_gpu_ticks += u64::from(steps - submitted);
                                if self.paused && steps != 0 && submitted == 0 {
                                    self.single_step = true;
                                }
                                self.frames += 1;
                            }
                            Ok(_) => {
                                self.failure =
                                    Some("GPU submitted more ticks than requested".into());
                                event_loop.exit();
                                return;
                            }
                            Err(error) => {
                                view.clear_live_gpu();
                                self.gpu_active = false;
                                self.gpu_failed = true;
                                self.end_drag();
                                self.sim.reset();
                                self.clock = Clock::default();
                                self.ticks = 0;
                                self.needs_redraw = true;
                                self.update_title(now);
                                eprintln!(
                                    "cloth_lab: live GPU stopped; restarting the preset on CPU: {error}"
                                );
                            }
                        }
                    }
                } else {
                    for _ in 0..steps {
                        self.sim.step(STEP_SECONDS);
                        self.ticks += 1;
                    }
                    if let Some(view) = self.view.as_mut() {
                        if let Err(error) = view.draw(&self.sim) {
                            self.failure = Some(error);
                            event_loop.exit();
                            return;
                        }
                        self.frames += 1;
                    }
                }
                if now.saturating_duration_since(self.last_title) > Duration::from_millis(400) {
                    self.update_title(now);
                }
                if self.max_frames.is_some_and(|n| self.frames >= n) {
                    println!(
                        "window frames={} ticks={} dropped_ticks={} rollbacks={} gpu_ticks={} unavailable_gpu_ticks={} gpu_fallback={}",
                        self.frames,
                        self.ticks,
                        self.clock.dropped_ticks(),
                        self.sim.rollbacks(),
                        self.submitted_gpu_ticks,
                        self.unsubmitted_gpu_ticks,
                        self.gpu_failed,
                    );
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, loop_: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            if self.occluded {
                loop_.set_control_flow(ControlFlow::Wait);
                return;
            }
            if self.needs_redraw || (!self.paused && Instant::now() >= self.next_frame) {
                window.request_redraw();
            }
            loop_.set_control_flow(if self.paused {
                ControlFlow::Wait
            } else {
                ControlFlow::WaitUntil(self.next_frame)
            });
        }
    }
}

pub(super) fn run(scene: Scene, max_frames: Option<usize>, prefer_gpu: bool) -> Result<(), String> {
    let loop_ = EventLoop::new().map_err(|error| error.to_string())?;
    let mut lab = Lab::new(scene, max_frames, prefer_gpu);
    loop_.run_app(&mut lab).map_err(|error| error.to_string())?;
    lab.failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_capsule_checks_visible_cylinder_and_cap() {
        let p = CapsulePose {
            center: Vec3::ZERO,
            radius: 0.5,
            half_segment: 1.0,
        };
        assert_eq!(ray_capsule(Vec3::Z * 2.0, Vec3::NEG_Z, p), Some(1.5));
        assert_eq!(ray_capsule(Vec3::Y * 3.0, Vec3::NEG_Y, p), Some(1.5));
        assert_eq!(ray_capsule(Vec3::new(0.6, 0.0, 3.0), Vec3::NEG_Z, p), None);
    }

    #[test]
    fn ray_picks_either_face_but_rejects_misses_and_behind() {
        let [a, b, c] = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let p = Vec3::new(0.2, 0.25, 1.0);
        assert_eq!(ray_triangle(p, Vec3::NEG_Z, a, b, c), Some(1.0));
        assert_eq!(ray_triangle(p, Vec3::NEG_Z, a, c, b), Some(1.0));
        assert!(ray_triangle(p, Vec3::Z, a, b, c).is_none());
        assert!(ray_triangle(p + Vec3::X, Vec3::NEG_Z, a, b, c).is_none());
    }
}
