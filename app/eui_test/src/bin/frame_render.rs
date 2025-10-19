use eui_test::{frame_render::FrameRenderUi, runtime};

fn main() {
    runtime::run_app::<FrameRenderUi>("Frame 渲染模式测试", (960, 600));
}
