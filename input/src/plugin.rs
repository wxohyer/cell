use cell_core::{App, Plugin, World};

use crate::{InputFrame, UiInputFrame};

// ECS plugin that exposes the UI input frame as a global resource.
pub struct UiInputPlugin;

impl Plugin for UiInputPlugin {
    fn build(&mut self, app: &mut App) {
        app.add_startup_system(ensure_ui_input_resource);
    }
}

fn ensure_ui_input_resource(world: &mut World) {
    if world.resource::<UiInputFrame>().is_none() {
        world.insert_resource(UiInputFrame::default());
    }
    if world.resource::<InputFrame>().is_none() {
        world.insert_resource(InputFrame::default());
    }
}
