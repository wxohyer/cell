use std::sync::Arc;

use winit::{dpi::PhysicalSize, event_loop::EventLoop, window::WindowBuilder};

fn main() {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window = Arc::new(
        WindowBuilder::new()
            .with_title("EUI 控件测试")
            .with_inner_size(PhysicalSize::new(800, 480))
            .build(&event_loop)
            .expect("failed to build window"),
    );

    pollster::block_on(eui_test::run(event_loop, window)).expect("event loop exited with error");
}
