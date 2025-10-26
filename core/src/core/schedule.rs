use std::collections::HashMap;

use super::{
    system::{System, SystemStage},
    world::World,
};

/// Holds startup and runtime systems for an [`App`](super::app::App).
#[derive(Default)]
pub struct Schedule {
    startup: Vec<Box<dyn System>>,
    stages: HashMap<SystemStage, Vec<Box<dyn System>>>,
}

impl Schedule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_startup_system<S>(&mut self, system: S)
    where
        S: System + 'static,
    {
        self.startup.push(Box::new(system));
    }

    pub fn add_system<S>(&mut self, stage: SystemStage, system: S)
    where
        S: System + 'static,
    {
        self.stages
            .entry(stage)
            .or_insert_with(Vec::new)
            .push(Box::new(system));
    }

    pub fn run_startup(&mut self, world: &mut World) {
        for system in &mut self.startup {
            system.run(world);
        }
    }

    pub fn run_all(&mut self, world: &mut World) {
        for stage in SystemStage::ordered() {
            if let Some(systems) = self.stages.get_mut(stage) {
                for system in systems {
                    system.run(world);
                }
            }
        }
    }
}
