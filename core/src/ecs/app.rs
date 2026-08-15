use super::{
    schedule::Schedule,
    system::{System, SystemStage},
    world::World,
};

// Pluggable configuration unit used to extend an app.
pub trait Plugin {
    fn build(&mut self, app: &mut App);
}

// Application orchestrator that owns a world and executes the registered schedule.
pub struct App {
    world: World,
    schedule: Schedule,
    started: bool,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self {
            world: World::new(),
            schedule: Schedule::new(),
            started: false,
        }
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    pub fn insert_resource<R>(&mut self, resource: R) -> &mut Self
    where
        R: super::component::Resource,
    {
        self.world.insert_resource(resource);
        self
    }

    pub fn add_startup_system<S>(&mut self, system: S) -> &mut Self
    where
        S: System + 'static,
    {
        self.schedule.add_startup_system(system);
        self
    }

    pub fn add_system<S>(&mut self, stage: SystemStage, system: S) -> &mut Self
    where
        S: System + 'static,
    {
        self.schedule.add_system(stage, system);
        self
    }

    pub fn add_plugin<P>(&mut self, mut plugin: P) -> &mut Self
    where
        P: Plugin,
    {
        plugin.build(self);
        self
    }

    fn initialize(&mut self) {
        if !self.started {
            self.schedule.run_startup(&mut self.world);
            self.started = true;
        }
    }

    pub fn update(&mut self) {
        self.initialize();
        self.schedule.run_all(&mut self.world);
    }

    pub fn run_frames(&mut self, frames: usize) {
        for _ in 0..frames {
            self.update();
        }
    }
}
