//! 按需 Descriptions 的窄窗口验收；复用正式工厂、布局、Input、主题与 Host。
use eui::{
    DeclarativeUi, DescriptionLayout, DescriptionSize, Descriptions, FontAtlas, SizeBox, Theme,
    UiActionKind, UiFrame, UiRuntime, UiValue, WidgetFactoryRegistry,
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::Vec2;
use std::collections::BTreeMap;
const XML: &str = r#"
<Panel class="root"><VBox class="body">
  <Label text="Descriptions · Native acceptance"/>
  <HBox spacing="10"><Button text="Dark" on-click="dark"/><Button text="Light" on-click="light"/><Button text="Border" on-click="border"/><Button text="Horizontal / Vertical" on-click="layout"/></HBox>
  <HBox spacing="10"><Button text="Large" on-click="large"/><Button text="Medium" on-click="medium"/><Button text="Small" on-click="small"/><Button text="Colon" on-click="colon"/></HBox>
  <HBox spacing="10"><Button text="Narrow 360" on-click="narrow"/><Button text="Wide 780" on-click="wide"/><Label text="Container columns: 0→1, 480→2, 720→3"/></HBox>
  <SizeBox id="width" width="780"><Descriptions id="details" title="Runtime details" bordered="true" responsive-columns="0:1,480:2,720:3">
    <DescriptionItem key="product" label="Product" text="Cell"/>
    <DescriptionItem key="target" label="Target" text="Native / Web"/>
    <DescriptionItem key="status" label="状态"><Badge status="success" text="Ready"/></DescriptionItem>
    <DescriptionItem key="version" label="Version" text="1.0" span="2"/>
    <DescriptionItem key="action" label="Action"><Button id="content-action" text="Content action" on-click="content"/></DescriptionItem>
    <DescriptionItem key="detail" label="配置说明" span="filled" text="只读字段支持跨列和真实内容。Narrow / Wide 改变容器宽度，不依赖平台窗口大小。&#10;第二行 English text checks paragraph measurement."/>
    <Extra><Button id="extra-action" text="Extra action" on-click="extra"/></Extra>
  </Descriptions></SizeBox>
  <Label bind="events"/>
</VBox></Panel>"#;
const CSS: &str = r#"
.root { padding: 0; background: token(color.canvas); border-color: none; }
.body { padding: 24; spacing: 16; background: token(color.canvas); }
Label { font-family: system-ui, sans-serif; font-size: 14; color: token(color.text); }
Button { width: 150; height: 34; }
"#;
struct Acceptance {
    ui: DeclarativeUi,
    extra: usize,
    content: usize,
}
impl EuiApplication for Acceptance {
    fn init() -> Self {
        Self {
            ui: DeclarativeUi::new_with_theme(
                XML,
                CSS,
                &WidgetFactoryRegistry::new(),
                BTreeMap::from([("events".into(), UiValue::Text("Extra 0 · Content 0".into()))]),
                Theme::dark(),
                FontAtlas::default(),
            )
            .expect("Descriptions acceptance XML"),
            extra: 0,
            content: 0,
        }
    }
    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }
    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.ui.capture_bindings(&frame);
        for action in &frame.actions {
            if action.kind != UiActionKind::Activated {
                continue;
            }
            let command = self.ui.command_for(action.source).unwrap_or("").to_owned();
            match command.as_str() {
                "dark" => {
                    self.ui.set_theme(Theme::dark()).expect("dark");
                }
                "light" => {
                    self.ui.set_theme(Theme::light()).expect("light");
                }
                "extra" => {
                    self.extra += 1;
                }
                "content" => {
                    self.content += 1;
                }
                "narrow" | "wide" => {
                    let id = self.ui.output().id("width").expect("width");
                    self.ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<SizeBox>()
                            .expect("SizeBox")
                            .set_width(Some(if command == "narrow" { 360. } else { 780. }));
                    });
                }
                _ => {
                    let id = self.ui.output().id("details").expect("details");
                    self.ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
                        let details = w
                            .as_any_mut()
                            .downcast_mut::<Descriptions>()
                            .expect("Descriptions");
                        match command.as_str() {
                            "border" => details.set_bordered(!details.is_bordered()),
                            "layout" => details.set_layout(
                                if details.layout_kind() == DescriptionLayout::Horizontal {
                                    DescriptionLayout::Vertical
                                } else {
                                    DescriptionLayout::Horizontal
                                },
                            ),
                            "large" => details.set_size(DescriptionSize::Large),
                            "medium" => details.set_size(DescriptionSize::Medium),
                            "small" => details.set_size(DescriptionSize::Small),
                            "colon" => details.set_colon(!details.colon()),
                            _ => {}
                        }
                    });
                }
            }
            self.ui.view_model_mut().insert(
                "events".into(),
                UiValue::Text(format!(
                    "Extra {} · Content {} · {command} (view state only)",
                    self.extra, self.content
                )),
            );
            changed = true;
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
    run_app::<Acceptance>(WindowSpec::new("Cell Descriptions Acceptance", (940, 820)))
}
