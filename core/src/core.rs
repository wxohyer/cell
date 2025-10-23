use std::any::{Any, TypeId};
use std::collections::HashMap;

// ============ Entity ============
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Entity(u64);

// ============ Component Trait ============
pub trait Component: Any + Send + Sync {}

// ============ Resource Trait ============
pub trait Resource: Any + Send + Sync {}

// ============ World ============
pub struct World {
    entities: Vec<Entity>,
    next_entity_id: u64,
    components: HashMap<TypeId, HashMap<Entity, Box<dyn Any>>>,
    resources: HashMap<TypeId, Box<dyn Any>>,
}

impl World {
    pub fn new() -> Self {
        Self {
            entities: Vec::new(),
            next_entity_id: 0,
            components: HashMap::new(),
            resources: HashMap::new(),
        }
    }

    pub fn spawn(&mut self) -> Entity {
        let entity = Entity(self.next_entity_id);
        self.next_entity_id += 1;
        self.entities.push(entity);
        entity
    }

    pub fn insert<T: Component>(&mut self, entity: Entity, component: T) {
        let type_id = TypeId::of::<T>();
        self.components
            .entry(type_id)
            .or_insert_with(HashMap::new)
            .insert(entity, Box::new(component));
    }

    pub fn get<T: Component>(&self, entity: Entity) -> Option<&T> {
        let type_id = TypeId::of::<T>();
        self.components
            .get(&type_id)?
            .get(&entity)?
            .downcast_ref::<T>()
    }

    pub fn get_mut<T: Component>(&mut self, entity: Entity) -> Option<&mut T> {
        let type_id = TypeId::of::<T>();
        self.components
            .get_mut(&type_id)?
            .get_mut(&entity)?
            .downcast_mut::<T>()
    }

    pub fn query<T: Component>(&self) -> Vec<(Entity, &T)> {
        let type_id = TypeId::of::<T>();
        if let Some(storage) = self.components.get(&type_id) {
            storage
                .iter()
                .filter_map(|(entity, component)| {
                    component.downcast_ref::<T>().map(|c| (*entity, c))
                })
                .collect()
        } else {
            Vec::new()
        }
    }

    pub fn query2<T1: Component, T2: Component>(&self) -> Vec<(Entity, &T1, &T2)> {
        let type_id1 = TypeId::of::<T1>();
        let type_id2 = TypeId::of::<T2>();

        if let (Some(storage1), Some(storage2)) = 
            (self.components.get(&type_id1), self.components.get(&type_id2)) {
            storage1
                .iter()
                .filter_map(|(entity, component1)| {
                    storage2.get(entity).and_then(|component2| {
                        Some((
                            *entity,
                            component1.downcast_ref::<T1>()?,
                            component2.downcast_ref::<T2>()?,
                        ))
                    })
                })
                .collect()
        } else {
            Vec::new()
        }
    }

    pub fn insert_resource<R: Resource>(&mut self, resource: R) {
        let type_id = TypeId::of::<R>();
        self.resources.insert(type_id, Box::new(resource));
    }

    pub fn get_resource<R: Resource>(&self) -> Option<&R> {
        let type_id = TypeId::of::<R>();
        self.resources.get(&type_id)?.downcast_ref::<R>()
    }

    pub fn get_resource_mut<R: Resource>(&mut self) -> Option<&mut R> {
        let type_id = TypeId::of::<R>();
        self.resources.get_mut(&type_id)?.downcast_mut::<R>()
    }
}

// ============ System Trait ============
pub trait System {
    fn run(&mut self, world: &mut World);
}

// ============ System Stages (生命周期阶段) ============
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemStage {
    Startup,      // 启动时执行一次
    PreUpdate,    // 更新前
    Update,       // 主更新
    PostUpdate,   // 更新后
    PreRender,    // 渲染前
    Render,       // 渲染
    PostRender,   // 渲染后
    Cleanup,      // 清理阶段
}

impl SystemStage {
    pub fn all_stages() -> Vec<SystemStage> {
        vec![
            SystemStage::PreUpdate,
            SystemStage::Update,
            SystemStage::PostUpdate,
            SystemStage::PreRender,
            SystemStage::Render,
            SystemStage::PostRender,
            SystemStage::Cleanup,
        ]
    }
}

// ============ Schedule (支持多阶段) ============
pub struct Schedule {
    startup_systems: Vec<Box<dyn System>>,
    stage_systems: HashMap<SystemStage, Vec<Box<dyn System>>>,
}

impl Schedule {
    pub fn new() -> Self {
        Self {
            startup_systems: Vec::new(),
            stage_systems: HashMap::new(),
        }
    }

    pub fn add_startup_system<S: System + 'static>(&mut self, system: S) {
        self.startup_systems.push(Box::new(system));
    }

    pub fn add_system<S: System + 'static>(&mut self, stage: SystemStage, system: S) {
        self.stage_systems
            .entry(stage)
            .or_insert_with(Vec::new)
            .push(Box::new(system));
    }

    pub fn run_startup(&mut self, world: &mut World) {
        println!("🎬 [Startup Stage]");
        for system in &mut self.startup_systems {
            system.run(world);
        }
    }

    pub fn run_frame(&mut self, world: &mut World) {
        for stage in SystemStage::all_stages() {
            if let Some(systems) = self.stage_systems.get_mut(&stage) {
                println!("  ⚙️  [{:?} Stage]", stage);
                for system in systems {
                    system.run(world);
                }
            }
        }
    }
}

// ============ App State (应用状态) ============
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppState {
    Loading,
    Menu,
    InGame,
    Paused,
    GameOver,
}

impl Resource for AppState {}

// ============ App ============
pub struct App {
    world: World,
    schedule: Schedule,
    is_initialized: bool,
}

impl App {
    pub fn new() -> Self {
        Self {
            world: World::new(),
            schedule: Schedule::new(),
            is_initialized: false,
        }
    }

    pub fn add_plugin<P: Plugin>(&mut self, mut plugin: P) -> &mut Self {
        plugin.build(self);
        self
    }

    pub fn add_startup_system<S: System + 'static>(&mut self, system: S) -> &mut Self {
        self.schedule.add_startup_system(system);
        self
    }

    pub fn add_system<S: System + 'static>(&mut self, stage: SystemStage, system: S) -> &mut Self {
        self.schedule.add_system(stage, system);
        self
    }

    pub fn insert_resource<R: Resource>(&mut self, resource: R) -> &mut Self {
        self.world.insert_resource(resource);
        self
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    fn initialize(&mut self) {
        if !self.is_initialized {
            println!("\n🚀 初始化应用...\n");
            self.schedule.run_startup(&mut self.world);
            self.is_initialized = true;
            println!("\n✅ 初始化完成\n");
        }
    }

    pub fn run_frame(&mut self) {
        if !self.is_initialized {
            self.initialize();
        }
        self.schedule.run_frame(&mut self.world);
    }

    pub fn run(&mut self, frames: usize) {
        self.initialize();
        
        for frame in 1..=frames {
            println!("\n{'=':<50} Frame {} {'=':<50}", "", frame, "");
            self.run_frame();
        }
    }
}

// ============ Plugin Trait ============
pub trait Plugin {
    fn build(&mut self, app: &mut App);
}

// ============ 组件定义 ============
#[derive(Debug, Clone)]
struct Position {
    x: f32,
    y: f32,
}
impl Component for Position {}

#[derive(Debug, Clone)]
struct Velocity {
    dx: f32,
    dy: f32,
}
impl Component for Velocity {}

#[derive(Debug, Clone)]
struct Health {
    current: i32,
    max: i32,
}
impl Component for Health {}

#[derive(Debug, Clone)]
struct Name(String);
impl Component for Name {}

#[derive(Debug, Clone)]
struct Lifetime {
    remaining: f32,  // 剩余生存时间（秒）
}
impl Component for Lifetime {}

// ============ 资源定义 ============
#[derive(Debug)]
struct Time {
    frame: u32,
    total_time: f32,
    delta_time: f32,
}
impl Resource for Time {}

#[derive(Debug)]
struct GameConfig {
    gravity: f32,
    max_speed: f32,
}
impl Resource for GameConfig {}

// ============ Startup Systems ============
struct InitializeWorldSystem;

impl System for InitializeWorldSystem {
    fn run(&mut self, world: &mut World) {
        println!("  🌍 初始化游戏世界");
        world.insert_resource(AppState::Loading);
    }
}

struct LoadResourcesSystem;

impl System for LoadResourcesSystem {
    fn run(&mut self, world: &mut World) {
        println!("  📦 加载游戏资源...");
        if let Some(state) = world.get_resource_mut::<AppState>() {
            *state = AppState::Menu;
            println!("  ✓ 资源加载完成，进入菜单状态");
        }
    }
}

// ============ PreUpdate Systems ============
struct TimeUpdateSystem;

impl System for TimeUpdateSystem {
    fn run(&mut self, world: &mut World) {
        if let Some(time) = world.get_resource_mut::<Time>() {
            time.frame += 1;
            time.total_time += time.delta_time;
        }
    }
}

struct InputSystem;

impl System for InputSystem {
    fn run(&mut self, world: &mut World) {
        // 模拟输入处理
        if let Some(state) = world.get_resource::<AppState>() {
            if *state == AppState::Menu && world.get_resource::<Time>().map_or(false, |t| t.frame == 2) {
                if let Some(state_mut) = world.get_resource_mut::<AppState>() {
                    *state_mut = AppState::InGame;
                    println!("    🎮 检测到输入：开始游戏");
                }
            }
        }
    }
}

// ============ Update Systems ============
struct MovementSystem;

impl System for MovementSystem {
    fn run(&mut self, world: &mut World) {
        let entities: Vec<Entity> = world
            .query2::<Position, Velocity>()
            .iter()
            .map(|(e, _, _)| *e)
            .collect();

        let delta = world.get_resource::<Time>().map_or(0.016, |t| t.delta_time);

        for entity in entities {
            if let (Some(pos), Some(vel)) = 
                (world.get_mut::<Position>(entity), world.get::<Velocity>(entity)) {
                pos.x += vel.dx * delta * 60.0;  // 归一化到 60 FPS
                pos.y += vel.dy * delta * 60.0;
            }
        }
    }
}

struct LifetimeSystem;

impl System for LifetimeSystem {
    fn run(&mut self, world: &mut World) {
        let delta = world.get_resource::<Time>().map_or(0.016, |t| t.delta_time);
        
        let entities: Vec<Entity> = world.query::<Lifetime>()
            .iter()
            .map(|(e, _)| *e)
            .collect();

        for entity in entities {
            if let Some(lifetime) = world.get_mut::<Lifetime>(entity) {
                lifetime.remaining -= delta;
            }
        }
    }
}

// ============ PostUpdate Systems ============
struct CollisionSystem;

impl System for CollisionSystem {
    fn run(&mut self, world: &mut World) {
        let positions: Vec<(Entity, String, f32, f32)> = world.query2::<Name, Position>()
            .iter()
            .map(|(e, n, p)| (*e, n.0.clone(), p.x, p.y))
            .collect();

        // 简单碰撞检测（距离 < 2.0）
        for i in 0..positions.len() {
            for j in (i + 1)..positions.len() {
                let (e1, n1, x1, y1) = &positions[i];
                let (e2, n2, x2, y2) = &positions[j];
                
                let dist = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
                if dist < 2.0 {
                    println!("    💥 碰撞检测: {} <-> {} (距离: {:.2})", n1, n2, dist);
                }
            }
        }
    }
}

// ============ Cleanup Systems ============
struct EntityCleanupSystem;

impl System for EntityCleanupSystem {
    fn run(&mut self, world: &mut World) {
        let to_remove: Vec<Entity> = world.query::<Lifetime>()
            .iter()
            .filter(|(_, lifetime)| lifetime.remaining <= 0.0)
            .map(|(e, _)| *e)
            .collect();

        for entity in to_remove {
            if let Some(name) = world.get::<Name>(entity) {
                println!("    🗑️  清理实体: {} (生命周期结束)", name.0);
            }
        }
    }
}

// ============ Render Systems ============
struct DebugRenderSystem;

impl System for DebugRenderSystem {
    fn run(&mut self, world: &mut World) {
        if let Some(time) = world.get_resource::<Time>() {
            println!("    [Time] Frame: {}, Total: {:.2}s", time.frame, time.total_time);
        }

        if let Some(state) = world.get_resource::<AppState>() {
            println!("    [State] {:?}", state);
        }

        for (entity, name, pos) in world.query2::<Name, Position>()
            .into_iter()
            .map(|(e, n, p)| (e, n, p))
            .collect::<Vec<_>>() {
            
            let lifetime_info = world.get::<Lifetime>(entity)
                .map(|l| format!(" [TTL: {:.1}s]", l.remaining))
                .unwrap_or_default();
            
            println!("    [{:?}] {}: ({:.1}, {:.1}){}",
                entity, name.0, pos.x, pos.y, lifetime_info);
        }
    }
}

// ============ 插件定义 ============

// 核心插件
struct CorePlugin;

impl Plugin for CorePlugin {
    fn build(&mut self, app: &mut App) {
        println!("📦 加载 CorePlugin");
        
        app.add_startup_system(InitializeWorldSystem)
           .add_startup_system(LoadResourcesSystem);
        
        app.insert_resource(Time {
            frame: 0,
            total_time: 0.0,
            delta_time: 0.016,
        });
        
        app.add_system(SystemStage::PreUpdate, TimeUpdateSystem);
    }
}

// 输入插件
struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&mut self, app: &mut App) {
        println!("📦 加载 InputPlugin");
        app.add_system(SystemStage::PreUpdate, InputSystem);
    }
}

// 物理插件
struct PhysicsPlugin {
    gravity: f32,
}

impl PhysicsPlugin {
    fn new(gravity: f32) -> Self {
        Self { gravity }
    }
}

impl Plugin for PhysicsPlugin {
    fn build(&mut self, app: &mut App) {
        println!("📦 加载 PhysicsPlugin (gravity: {})", self.gravity);
        
        app.insert_resource(GameConfig {
            gravity: self.gravity,
            max_speed: 10.0,
        });

        app.add_system(SystemStage::Update, MovementSystem)
           .add_system(SystemStage::Update, LifetimeSystem)
           .add_system(SystemStage::PostUpdate, CollisionSystem)
           .add_system(SystemStage::Cleanup, EntityCleanupSystem);
    }
}

// 渲染插件
struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&mut self, app: &mut App) {
        println!("📦 加载 RenderPlugin");
        app.add_system(SystemStage::Render, DebugRenderSystem);
    }
}

// 游戏内容插件
struct GameContentPlugin;

impl Plugin for GameContentPlugin {
    fn build(&mut self, app: &mut App) {
        println!("📦 加载 GameContentPlugin");
        
        let world = app.world_mut();
        
        // 创建玩家
        let player = world.spawn();
        world.insert(player, Name("Player".to_string()));
        world.insert(player, Position { x: 0.0, y: 0.0 });
        world.insert(player, Velocity { dx: 1.0, dy: 0.5 });
        world.insert(player, Health { current: 100, max: 100 });
        
        // 创建敌人
        let enemy = world.spawn();
        world.insert(enemy, Name("Enemy".to_string()));
        world.insert(enemy, Position { x: 10.0, y: 5.0 });
        world.insert(enemy, Velocity { dx: -0.8, dy: 0.3 });
        world.insert(enemy, Lifetime { remaining: 3.0 });  // 3秒后消失
        
        // 创建临时物体
        let projectile = world.spawn();
        world.insert(projectile, Name("Projectile".to_string()));
        world.insert(projectile, Position { x: 5.0, y: 5.0 });
        world.insert(projectile, Velocity { dx: 2.0, dy: 0.0 });
        world.insert(projectile, Lifetime { remaining: 2.0 });  // 2秒后消失
        
        println!("  ✓ 创建游戏实体");
    }
}

// ============ Main 函数 ============
fn main() {
    println!("🎮 Bevy-like ECS 框架 - 完整生命周期演示\n");
    
    let mut app = App::new();

    // 按顺序加载插件
    app
        .add_plugin(CorePlugin)              // 核心系统
        .add_plugin(InputPlugin)             // 输入系统
        .add_plugin(PhysicsPlugin::new(-9.8)) // 物理系统
        .add_plugin(RenderPlugin)            // 渲染系统
        .add_plugin(GameContentPlugin);      // 游戏内容

    println!("\n{'=':<100}");
    println!("开始游戏循环");
    println!("{'=':<100}");

    // 运行 6 帧（足够看到实体生命周期结束）
    app.run(6);

    println!("\n{'=':<100}");
    println!("✅ 游戏循环结束");
    println!("{'=':<100}");
}