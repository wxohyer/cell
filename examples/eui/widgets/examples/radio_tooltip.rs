//! Radio / Tooltip 窄界面验收：复用正式 XML、绑定、Input 与 Native Host。
//! 用于诊断完整 Showcase 状态读取受限的情况，不替代完整产品页验收。
use eui::{
    DeclarativeUi, FontAtlas, Theme, UiActionKind, UiFrame, UiRuntime, UiValue,
    WidgetFactoryRegistry,
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::Vec2;
use std::collections::BTreeMap;

const XML: &str = r#"
<Panel class="root"><VBox class="body">
  <Label text="Radio / Tooltip · Native acceptance"/>
  <HBox spacing="12"><Button text="Dark" on-click="dark"/><Button text="Light" on-click="light"/><Label bind="choice"/></HBox>
  <Label text="Radio: arrows skip Pear; Home / End; Tab enters the next group"/>
  <HBox spacing="24">
    <RadioGroup id="horizontal" bind="choice" semantics-label="Horizontal fruit"><Item key="apple" text="Apple"/><Item key="pear" text="Pear" disabled="true"/><Item key="orange" text="Orange"/></RadioGroup>
    <RadioGroup id="vertical" orientation="vertical" bind="choice" semantics-label="Vertical fruit"><Item key="apple" text="Apple"/><Item key="pear" text="Pear" disabled="true"/><Item key="orange" text="Orange"/></RadioGroup>
  </HBox>
  <HBox spacing="16">
    <RadioGroup id="outline" option-type="button" bind="choice" semantics-label="Outline fruit"><Item key="apple" text="Apple"/><Item key="pear" text="Pear" disabled="true"/><Item key="orange" text="Orange"/></RadioGroup>
    <RadioGroup id="solid" option-type="button" button-style="solid" bind="choice" semantics-label="Solid fruit"><Item key="apple" text="Apple"/><Item key="pear" text="Pear" disabled="true"/><Item key="orange" text="Orange"/></RadioGroup>
  </HBox>
  <RadioGroup id="disabled" value="apple" disabled="true" semantics-label="Disabled fruit"><Item key="apple" text="Apple"/><Item key="orange" text="Orange"/></RadioGroup>
  <SizeBox width="620"><RadioGroup id="block" block="true" option-type="button" value="desktop"><Item key="desktop" text="Desktop"/><Item key="web" text="Web"/><Item key="all" text="All"/></RadioGroup></SizeBox>
  <Label text="Tooltip: focus or hover; Escape dismisses; child click remains active"/>
  <HBox spacing="16">
    <Tooltip id="tip-default" title="Save current changes"><Button id="tip-child" text="Hover / Focus" on-click="child"/></Tooltip>
    <Tooltip id="tip-click" trigger="click" title="Click again or Escape to close"><Button text="Click tooltip"/></Tooltip>
    <Tooltip id="tip-empty" title=""><Button text="Empty title"/></Tooltip>
    <Tooltip id="tip-long" title="第一行&#10;Second line&#10;较长的第三行 English text" placement="right"><Button text="Multiline / Right"/></Tooltip>
  </HBox>
  <Label bind="status"/>
</VBox></Panel>"#;
const CSS: &str = r#"
.root { background: token(color.canvas); padding: 0; border-color: none; }
.body { padding: 24; spacing: 18; background: token(color.canvas); }
Label { color: token(color.text); font-size: 14; font-family: system-ui, sans-serif; }
Button { width: 150; height: 36; }
"#;
struct Acceptance {
    ui: DeclarativeUi,
    child_clicks: usize,
}
impl Acceptance {
    /// 仅在显式配置的本机 QA 路径追加归一事件，区分工具点击和真正的语义激活。
    fn trace_frame(&self, frame: &UiFrame) {
        use std::io::Write;
        let Some(path) = std::env::var_os("CELL_COMPONENT_QA_LOG") else {
            return;
        };
        let interesting = |kind: &eui::UiEventKind| {
            matches!(
                kind,
                eui::UiEventKind::Key(_)
                    | eui::UiEventKind::KeyState { .. }
                    | eui::UiEventKind::Focus(_)
            ) || matches!(kind, eui::UiEventKind::Pointer(p) if matches!(p.kind, eui::PointerEventKind::Down | eui::PointerEventKind::Up))
        };
        if frame.actions.is_empty() && !frame.ui_events.iter().any(|e| interesting(&e.event.kind)) {
            return;
        }
        let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        else {
            return;
        };
        let _ = writeln!(
            file,
            "FRAME window_focus={} focus={:?}",
            self.ui.runtime().scene().is_window_focused(),
            self.ui.runtime().scene().focused_widget()
        );
        for name in ["tip-click", "tip-default"] {
            if let Some(id) = self.ui.output().id(name) {
                self.ui.runtime().scene().with_widget(id, |w| {
                    let tip = w.as_any().downcast_ref::<eui::Tooltip>().expect("Tooltip");
                    let _ = writeln!(
                        file,
                        "TIP {name} id={id} child={} open={}",
                        tip.child().id(),
                        tip.is_open()
                    );
                });
            }
        }
        for event in &frame.ui_events {
            if interesting(&event.event.kind) {
                let _ = writeln!(
                    file,
                    "EVENT {:?} widget={} target={} {:?}",
                    event.phase, event.widget, event.event.target, event.event.kind
                );
            }
        }
        for action in &frame.actions {
            let _ = writeln!(
                file,
                "ACTION {:?} source={} {:?}",
                action.kind, action.source, action.value
            );
        }
    }
}
impl EuiApplication for Acceptance {
    fn init() -> Self {
        Self {
            ui: DeclarativeUi::new_with_theme(
                XML,
                CSS,
                &WidgetFactoryRegistry::new(),
                BTreeMap::from([
                    ("choice".into(), UiValue::Text("apple".into())),
                    ("status".into(), UiValue::Text("Ready".into())),
                ]),
                Theme::dark(),
                FontAtlas::default(),
            )
            .expect("valid acceptance document"),
            child_clicks: 0,
        }
    }
    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }
    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        self.trace_frame(&frame);
        let mut changed = self.ui.capture_bindings(&frame);
        for action in &frame.actions {
            if action.kind == UiActionKind::Activated {
                match self.ui.command_for(action.source) {
                    Some("light") => {
                        self.ui.set_theme(Theme::light()).expect("light theme");
                        changed = true;
                    }
                    Some("dark") => {
                        self.ui.set_theme(Theme::dark()).expect("dark theme");
                        changed = true;
                    }
                    Some("child") => {
                        self.child_clicks += 1;
                        changed = true;
                    }
                    _ => {}
                }
            }
            if matches!(
                action.kind,
                UiActionKind::Opened
                    | UiActionKind::Closed
                    | UiActionKind::SelectionChanged
                    | UiActionKind::Activated
            ) {
                self.ui.view_model_mut().insert(
                    "status".into(),
                    UiValue::Text(format!(
                        "{:?} {:?} · child clicks {}",
                        action.kind, action.value, self.child_clicks
                    )),
                );
                changed = true;
            }
        }
        changed |= self.ui.apply_bindings();
        if changed {
            let (base, overlay) = self.ui.runtime_mut().render_split(size);
            FrameOutput::with_overlay(base, overlay, true)
        } else {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
    }
}
fn main() -> anyhow::Result<()> {
    run_app::<Acceptance>(WindowSpec::new("Cell Radio Tooltip Acceptance", (960, 740)))
}
