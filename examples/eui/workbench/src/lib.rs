//! Interactive, business-neutral validation program for `eui_components::Workbench`.

#[cfg(not(target_arch = "wasm32"))]
mod floating;
mod ui;

#[cfg(not(target_arch = "wasm32"))]
use eui::{UiFrame, UiRuntime};
#[cfg(target_arch = "wasm32")]
use eui_winit::run_app;
#[cfg(not(target_arch = "wasm32"))]
use eui_winit::{
    AuxiliaryWindowRequest, EuiApplication, FrameOutput, HostWindowId, MultiWindowEuiApplication,
    NativeMenuGroup, WindowChromeHitTest, run_multi_window_app,
};
use eui_winit::{PlatformCapabilities, WindowSpec};
#[cfg(not(target_arch = "wasm32"))]
use floating::FloatingViewDemo;
#[cfg(not(target_arch = "wasm32"))]
use math::Vec2;
pub use ui::WorkbenchDemo;

#[cfg(not(target_arch = "wasm32"))]
enum WorkbenchHostApp {
    Main(Box<WorkbenchDemo>),
    Floating(Box<FloatingViewDemo>),
}

#[cfg(not(target_arch = "wasm32"))]
impl EuiApplication for WorkbenchHostApp {
    fn init() -> Self {
        Self::Main(Box::default())
    }

    fn runtime(&self) -> &UiRuntime {
        match self {
            Self::Main(app) => app.runtime(),
            Self::Floating(app) => app.runtime(),
        }
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        match self {
            Self::Main(app) => app.runtime_mut(),
            Self::Floating(app) => app.runtime_mut(),
        }
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        match self {
            Self::Main(app) => app.update(input, size),
            Self::Floating(app) => app.update(input, size),
        }
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        match self {
            Self::Main(app) => app.process_frame(frame, size),
            Self::Floating(app) => app.process_frame(frame, size),
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        match self {
            Self::Main(app) => app.needs_continuous_redraw(),
            Self::Floating(app) => app.needs_continuous_redraw(),
        }
    }

    fn window_chrome_hit_test(&self, position: Vec2, window_size: Vec2) -> WindowChromeHitTest {
        match self {
            Self::Main(app) => app.window_chrome_hit_test(position, window_size),
            Self::Floating(_) => WindowChromeHitTest::Client,
        }
    }

    fn window_chrome_interactive_regions(&self, window_size: Vec2) -> Vec<math::Rect> {
        match self {
            Self::Main(app) => app.window_chrome_interactive_regions(window_size),
            Self::Floating(_) => Vec::new(),
        }
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        match self {
            Self::Main(app) => app.native_menu_groups(),
            Self::Floating(app) => app.native_menu_groups(),
        }
    }

    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        match self {
            Self::Main(app) => app.handle_native_menu_command(command),
            Self::Floating(app) => app.handle_native_menu_command(command),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl MultiWindowEuiApplication for WorkbenchHostApp {
    fn take_auxiliary_window_requests(&mut self) -> Vec<AuxiliaryWindowRequest<Self>> {
        let Self::Main(main) = self else {
            return Vec::new();
        };
        let theme = main.runtime().theme();
        main.take_floating_requests()
            .into_iter()
            .filter_map(|request| {
                let return_group = request.source_group.clone();
                let view = main.detach_floating_view(&request)?;
                let title = format!("Floating · {}", request.view);
                Some(AuxiliaryWindowRequest::new(
                    WindowSpec::new(title, (760, 520)).with_min_size(480, 320),
                    Self::Floating(Box::new(FloatingViewDemo::new(view, return_group, theme))),
                ))
            })
            .collect()
    }

    fn auxiliary_window_closed(&mut self, _id: HostWindowId, app: Self) {
        let (Self::Main(main), Self::Floating(floating)) = (self, app) else {
            return;
        };
        let floating = *floating;
        let return_group = floating.return_group().to_owned();
        if let Some(view) = floating.into_view() {
            main.restore_floating_view(&return_group, view);
        }
    }

    fn auxiliary_window_open_failed(&mut self, app: Self, error: &anyhow::Error) {
        let (Self::Main(main), Self::Floating(floating)) = (self, app) else {
            return;
        };
        let floating = *floating;
        let return_group = floating.return_group().to_owned();
        if let Some(view) = floating.into_view() {
            main.restore_floating_view(&return_group, view);
        }
        main.report_floating_error(error);
    }

    fn window_close_requested(&mut self) -> bool {
        matches!(self, Self::Floating(app) if app.close_requested())
    }
}

pub fn run() -> anyhow::Result<()> {
    let platform = PlatformCapabilities::current();
    let mut spec =
        WindowSpec::new("Cell Workbench · VS Code Layout Lab", (1440, 900)).with_min_size(900, 620);
    if platform.supports_title_bar_overlay() {
        spec = spec.with_title_bar_overlay();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        run_multi_window_app::<WorkbenchHostApp>(spec)
    }
    #[cfg(target_arch = "wasm32")]
    {
        run_app::<WorkbenchDemo>(spec)
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    console_error_panic_hook::set_once();
    run().map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}
