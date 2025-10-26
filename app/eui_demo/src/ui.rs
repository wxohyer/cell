use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use core::{App as EcsApp, Entity, Plugin, SystemStage, World};
use eui::{
    Button, ButtonEvent, HBox, Label, Panel, SharedFontAtlas, SharedImageAtlas, Switch,
    SwitchEvent, Text, TextStyle, UiFrame, UiRuntime, UiScene, UiTextureAtlas, VBox, Widget,
    WidgetId,
};
use eui_test::runtime::DemoUi;
use math::{Color32, UiMesh, Vec2};

const EMPTY_LOG_MESSAGE: &str = "日志：暂无事件";

// === ECS resources & components ===

#[derive(Clone, Copy)]
struct TimeState {
    frame: u64,
    elapsed: f32,
    delta: f32,
}

impl Default for TimeState {
    fn default() -> Self {
        Self {
            frame: 0,
            elapsed: 0.0,
            delta: 1.0 / 60.0,
        }
    }
}

#[derive(Default)]
struct CounterState {
    value: u32,
    auto_increment: bool,
}

#[derive(Clone)]
struct Name(pub String);

#[derive(Clone, Copy)]
struct Position {
    x: f32,
    y: f32,
}

#[derive(Clone, Copy)]
struct Velocity {
    vx: f32,
    vy: f32,
}

#[derive(Clone)]
struct UiAssets {
    font_atlas: SharedFontAtlas,
    image_atlas: SharedImageAtlas,
}

impl UiAssets {
    fn new(font_atlas: SharedFontAtlas, image_atlas: SharedImageAtlas) -> Self {
        Self {
            font_atlas,
            image_atlas,
        }
    }
}

struct UiLog {
    entries: VecDeque<String>,
    capacity: usize,
}

impl UiLog {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    fn push(&mut self, message: impl Into<String>) {
        if self.capacity == 0 {
            return;
        }
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(message.into());
    }

    fn formatted(&self) -> String {
        if self.entries.is_empty() {
            EMPTY_LOG_MESSAGE.to_string()
        } else {
            self.entries
                .iter()
                .rev()
                .cloned()
                .collect::<Vec<String>>()
                .join("\n")
        }
    }
}

impl Default for UiLog {
    fn default() -> Self {
        UiLog::new(12)
    }
}

// === ECS systems ===

fn advance_time(world: &mut World) {
    if let Some(time) = world.resource_mut::<TimeState>() {
        time.frame = time.frame.saturating_add(1);
        time.elapsed += time.delta;
    }
}

fn integrate_velocity(world: &mut World) {
    let delta = world
        .resource::<TimeState>()
        .map(|t| t.delta)
        .unwrap_or(0.016);
    let velocities: Vec<(Entity, (f32, f32))> = world
        .query::<Velocity>()
        .into_iter()
        .map(|(entity, vel)| (entity, (vel.vx, vel.vy)))
        .collect();

    for (entity, (vx, vy)) in velocities {
        if let Some(position) = world.get_component_mut::<Position>(entity) {
            position.x += vx * delta * 60.0;
            position.y += vy * delta * 60.0;
        }
    }
}

fn auto_increment_counter(world: &mut World) {
    let mut new_value = None;
    if let Some(counter) = world.resource_mut::<CounterState>() {
        if counter.auto_increment {
            counter.value = counter.value.saturating_add(1);
            new_value = Some(counter.value);
        }
    }
    if let Some(value) = new_value {
        if let Some(log) = world.resource_mut::<UiLog>() {
            log.push(format!("自动计数 -> {}", value));
        }
    }
}

// === Plugin wiring ===

struct DemoWorldPlugin;

impl Plugin for DemoWorldPlugin {
    fn build(&mut self, app: &mut EcsApp) {
        app.add_startup_system(setup_ui_resources);

        if app.world().resource::<TimeState>().is_none() {
            app.insert_resource(TimeState::default());
        }
        if app.world().resource::<CounterState>().is_none() {
            app.insert_resource(CounterState::default());
        }
        if app.world().resource::<UiLog>().is_none() {
            app.insert_resource(UiLog::default());
        }

        app.add_startup_system(|world: &mut World| {
            let entity = world.spawn();
            world.insert_component(entity, Name("ECS 观察者".to_string()));
            world.insert_component(entity, Position { x: 0.0, y: 0.0 });
            world.insert_component(entity, Velocity { vx: 0.35, vy: 0.15 });
        });

        app.add_system(SystemStage::PreUpdate, advance_time);
        app.add_system(SystemStage::Update, integrate_velocity);
        app.add_system(SystemStage::Update, auto_increment_counter);
    }
}

fn setup_ui_resources(world: &mut World) {
    if world.resource::<UiAssets>().is_some() {
        return;
    }
    let font_atlas = Rc::new(RefCell::new(eui::FontAtlas::from_bytes(include_bytes!(
        "../../../eui/assets/fonts/simsun.ttf"
    ))));
    let image_atlas = UiTextureAtlas::default_shared();
    world.insert_resource(UiAssets::new(font_atlas, image_atlas));
}

// === Demo UI implementation ===

pub struct EcsDemoUi {
    runtime: UiRuntime,
    font_atlas: eui::SharedFontAtlas,
    image_atlas: eui::SharedImageAtlas,
    ecs_app: EcsApp,
    frame_label: WidgetId,
    counter_label: WidgetId,
    auto_status_label: WidgetId,
    auto_switch: WidgetId,
    increment_button: WidgetId,
    entity_label: WidgetId,
    log_label: WidgetId,
    ui_dirty: bool,
}

impl DemoUi for EcsDemoUi {
    fn init() -> Self {
        let mut ecs_app = EcsApp::new();
        ecs_app
            .add_plugin(DemoWorldPlugin)
            .add_plugin(input::UiInputPlugin);
        ecs_app.update();

        let assets = ecs_app
            .world()
            .resource::<UiAssets>()
            .expect("UI assets must be loaded during startup")
            .clone();
        let font_atlas = assets.font_atlas.clone();
        let image_atlas = assets.image_atlas.clone();

        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(18.0);

        let mut column = VBox::new();
        column.set_spacing(12.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 28.0;
        title_style.color = Color32::from_rgb(226, 238, 255);
        column.push(Text::new("ECS + EUI Demo", title_style));

        let mut subtitle_style = TextStyle::default();
        subtitle_style.font_size = 16.0;
        subtitle_style.color = Color32::from_rgb(182, 195, 220);
        column.push(Text::new(
            "演示基于 Bevy 风格的 ECS 框架如何驱动 EUI 界面。",
            subtitle_style,
        ));

        let counter_label = column.push(Label::new("计数器：0"));

        let mut controls = HBox::new();
        controls.set_spacing(12.0);

        let increment_button = Button::new("手动 +1");
        let increment_button_id = increment_button.id();
        controls.push(increment_button);

        let auto_switch = Switch::new();
        let auto_switch_id = auto_switch.id();
        controls.push(auto_switch);

        let auto_status_label = controls.push(Label::new("自动增长：关闭"));
        column.add_child(Box::new(controls));

        let frame_label = column.push(Label::new("帧：0  (累计 0.00 秒)"));
        let entity_label = column.push(Label::new("ECS 观察者 @ (0.0, 0.0)"));
        let log_label = column.push(Label::new(EMPTY_LOG_MESSAGE));

        root.add_child(Box::new(column));

        let scene = UiScene::with_shared_resources(root, font_atlas.clone(), image_atlas.clone());
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            font_atlas,
            image_atlas,
            ecs_app,
            frame_label,
            counter_label,
            auto_status_label,
            auto_switch: auto_switch_id,
            increment_button: increment_button_id,
            entity_label,
            log_label,
            ui_dirty: true,
        }
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.font_atlas.clone()
    }

    fn image_atlas(&self) -> eui::SharedImageAtlas {
        self.image_atlas.clone()
    }

    fn apply_input(&mut self, input: &input::UiInputFrame) {
        if let Some(frame) = self
            .ecs_app
            .world_mut()
            .resource_mut::<input::UiInputFrame>()
        {
            *frame = input.clone();
        }
        input.apply(&mut self.runtime);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        self.ecs_app.update();
        self.ui_dirty |= self.sync_ui_from_world();
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut actions_triggered = false;

        for (id, event) in &frame.button_events {
            if *id == self.increment_button && matches!(event, ButtonEvent::Clicked) {
                actions_triggered |= self.increment_counter();
            }
        }

        for (id, event) in &frame.switch_events {
            if *id == self.auto_switch {
                if let SwitchEvent::Toggled(state) = event {
                    actions_triggered |= self.set_auto_mode(*state);
                }
            }
        }

        if actions_triggered {
            self.ui_dirty |= self.sync_ui_from_world();
        }

        if self.ui_dirty {
            let mesh = self.runtime.render(size);
            self.ui_dirty = false;
            mesh
        } else {
            frame.mesh
        }
    }
}

impl EcsDemoUi {
    fn sync_ui_from_world(&mut self) -> bool {
        let world = self.ecs_app.world();
        let time_info = world
            .resource::<TimeState>()
            .map(|time| (time.frame, time.elapsed));
        let counter_info = world
            .resource::<CounterState>()
            .map(|counter| (counter.value, counter.auto_increment));
        let entity_info = world
            .query2::<Name, Position>()
            .into_iter()
            .next()
            .map(|(_, name, position)| (name.0.clone(), position.x, position.y));
        let log_text = world.resource::<UiLog>().map(|log| log.formatted());

        let mut changed = false;

        if let Some((frame, elapsed)) = time_info {
            changed |= self.set_label_text(
                self.frame_label,
                format!("帧：{}  (累计 {:.2} 秒)", frame, elapsed),
            );
        }

        if let Some((value, auto)) = counter_info {
            changed |= self.set_label_text(self.counter_label, format!("计数器：{}", value));
            changed |= self.set_label_text(
                self.auto_status_label,
                if auto {
                    "自动增长：开启"
                } else {
                    "自动增长：关闭"
                },
            );
            changed |= self.set_switch_state(self.auto_switch, auto);
        }

        if let Some((name, x, y)) = entity_info {
            changed |= self.set_label_text(self.entity_label, format!("{name} @ ({x:.1}, {y:.1})"));
        }

        if let Some(text) = log_text {
            changed |= self.set_label_text(self.log_label, text);
        }

        changed
    }

    fn increment_counter(&mut self) -> bool {
        let world = self.ecs_app.world_mut();
        let mut updated = false;
        let mut new_value = None;
        {
            if let Some(counter) = world.resource_mut::<CounterState>() {
                counter.value = counter.value.saturating_add(1);
                new_value = Some(counter.value);
                updated = true;
            }
        }
        if let Some(value) = new_value {
            if let Some(log) = world.resource_mut::<UiLog>() {
                log.push(format!("手动计数 -> {}", value));
            }
        }
        updated
    }

    fn set_auto_mode(&mut self, enabled: bool) -> bool {
        let world = self.ecs_app.world_mut();
        let mut changed = false;
        {
            if let Some(counter) = world.resource_mut::<CounterState>() {
                if counter.auto_increment != enabled {
                    counter.auto_increment = enabled;
                    changed = true;
                }
            }
        }
        if changed {
            if let Some(log) = world.resource_mut::<UiLog>() {
                if enabled {
                    log.push("已启用自动增长");
                } else {
                    log.push("已关闭自动增长");
                }
            }
        }
        changed
    }

    fn set_label_text(&mut self, id: WidgetId, text: impl Into<String>) -> bool {
        let new_text = text.into();
        if let Some(widget) = self.runtime.scene_mut().widget_mut(id) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                if label.text() != new_text {
                    label.set_text(new_text);
                    return true;
                }
            }
        }
        false
    }

    fn set_switch_state(&mut self, id: WidgetId, checked: bool) -> bool {
        if let Some(widget) = self.runtime.scene_mut().widget_mut(id) {
            if let Some(switch) = widget.as_any_mut().downcast_mut::<Switch>() {
                if switch.checked() != checked {
                    switch.set_checked(checked);
                    return true;
                }
            }
        }
        false
    }
}
