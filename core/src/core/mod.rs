pub mod app;
pub mod component;
pub mod entity;
pub mod schedule;
pub mod system;
pub mod world;

pub use app::{App, Plugin};
pub use component::{Component, Resource};
pub use entity::Entity;
pub use schedule::Schedule;
pub use system::{System, SystemStage};
pub use world::World;

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Counter(u32);

    #[test]
    fn startup_and_update_systems_execute() {
        let mut app = App::new();
        app.insert_resource(Counter::default());
        app.add_startup_system(|world: &mut World| {
            let entity = world.spawn();
            world.insert_component(entity, 5_i32);
        });
        app.add_system(SystemStage::Update, |world: &mut World| {
            let value = world
                .query::<i32>()
                .first()
                .map(|(_, value)| **value)
                .unwrap();
            let counter = world.resource_mut::<Counter>().unwrap();
            counter.0 += value as u32;
        });

        app.run_frames(4);
        assert_eq!(app.world().resource::<Counter>().unwrap().0, 20);
    }

    #[test]
    fn plugin_configures_app() {
        struct DemoPlugin;
        impl Plugin for DemoPlugin {
            fn build(&mut self, app: &mut App) {
                app.insert_resource::<Counter>(Counter(1));
                app.add_system(SystemStage::Update, |world: &mut World| {
                    world.resource_mut::<Counter>().unwrap().0 += 2;
                });
            }
        }

        let mut app = App::new();
        app.add_plugin(DemoPlugin);
        app.run_frames(3);
        assert_eq!(app.world().resource::<Counter>().unwrap().0, 7);
    }
}
