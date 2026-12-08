//! 蓝图库源码视图（`LibrarySourceView`）与库表单意图/导航同步实现。

use super::*;

#[derive(Debug)]
pub enum LibraryFormIntent {
    CancelSource,
    OpenSource,
    Slots,
    Refresh,
    Select(usize),
    Name(String),
    Use,
    Extract,
}

/// 库选择与抽取控件共用的只读状态。
#[derive(Clone, Copy)]
pub struct LibraryFormState<'a> {
    pub choices: &'a [String],
    pub selected: Option<usize>,
    pub asset_name: &'a str,
    pub status: &'a str,
    pub ready: bool,
    pub can_extract: bool,
    pub can_open: bool,
    pub host_controls: bool,
}

impl BlueprintAuthorForm {
    pub fn library_intent(&self, action: &UiAction) -> Option<LibraryFormIntent> {
        library_intent_for(&self.template, action)
    }
    pub fn sync_library(&self, ui: &mut DeclarativeUi, state: LibraryFormState<'_>) {
        sync_library_for(&self.template, ui, state)
    }
}
thread_local! {static SOURCE_FORM:ParsedTemplate=ParsedTemplate::parse("blueprint","behavior-source",1,include_str!("../../ui/behavior-source.eui.xml"),"").expect("source form");}
/// 库来源、打开与抽取控件的保留式模板视图，操作能力由 Host 投影。
pub struct LibrarySourceView {
    template: TemplateInstance,
}
impl LibrarySourceView {
    pub fn new(theme: &Theme) -> (WidgetRef, Self) {
        let mut template = SOURCE_FORM.with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("source build")
        });
        let root = template.take_root();
        (root, Self { template })
    }
    pub fn output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
    pub fn intent(&self, action: &UiAction) -> Option<LibraryFormIntent> {
        library_intent_for(&self.template, action)
    }
    pub fn sync_controls(&self, ui: &mut DeclarativeUi, state: LibraryFormState<'_>) {
        sync_library_for(&self.template, ui, state);
    }
    pub fn sync(
        &self,
        ui: &mut DeclarativeUi,
        choices: &[String],
        selected: Option<usize>,
        asset_name: &str,
        status: &str,
        ready: bool,
    ) {
        sync_library_for(
            &self.template,
            ui,
            LibraryFormState {
                choices,
                selected,
                asset_name,
                status,
                ready,
                can_extract: false,
                can_open: true,
                host_controls: true,
            },
        )
    }
}
fn library_intent_for(template: &TemplateInstance, action: &UiAction) -> Option<LibraryFormIntent> {
    if template.id("library-choice") == Some(action.source)
        && action.kind == UiActionKind::SelectionChanged
        && let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
    {
        return key.parse().ok().map(LibraryFormIntent::Select);
    }
    if template.id("library-name") == Some(action.source)
        && action.kind == UiActionKind::ValueChanged
        && let UiActionValue::Text(text) = &action.value
    {
        return Some(LibraryFormIntent::Name(text.clone()));
    }
    if action.kind != UiActionKind::Activated {
        return None;
    }
    [
        ("library-cancel", LibraryFormIntent::CancelSource),
        ("library-open", LibraryFormIntent::OpenSource),
        ("slot-refresh", LibraryFormIntent::Slots),
        ("library-refresh", LibraryFormIntent::Refresh),
        ("library-use", LibraryFormIntent::Use),
        ("library-extract", LibraryFormIntent::Extract),
    ]
    .into_iter()
    .find(|(id, _)| template.id(id) == Some(action.source))
    .map(|(_, intent)| intent)
}
fn sync_library_for(
    template: &TemplateInstance,
    ui: &mut DeclarativeUi,
    state: LibraryFormState<'_>,
) {
    use crate::form_projection as projection;
    let LibraryFormState {
        choices,
        selected,
        asset_name,
        status,
        ready,
        can_extract,
        can_open,
        host_controls,
    } = state;
    let scene = ui.runtime_mut().scene_mut();
    let options = choices
        .iter()
        .enumerate()
        .map(|(i, s)| SelectOption::new(i.to_string(), s))
        .collect();
    projection::select(
        scene,
        template.id("library-choice").unwrap(),
        options,
        selected,
        ready,
    );
    projection::input(
        scene,
        template.id("library-name").unwrap(),
        asset_name,
        !host_controls,
    );
    let status = if host_controls {
        status
    } else {
        "蓝图库仅保存共享代码；实例参数在使用此库的宿主资源中编辑。"
    };
    projection::label(scene, template.id("library-status").unwrap(), status);
    for key in [
        "library-refresh",
        "library-use",
        "library-extract",
        "slot-refresh",
        "library-open",
        "library-cancel",
    ] {
        let enabled = match key {
            "library-cancel" => true,
            _ if !host_controls => false,
            "library-use" => ready && selected.is_some(),
            "library-extract" => can_extract,
            "library-open" => can_open,
            _ => true,
        };
        projection::button(scene, template.id(key).unwrap(), enabled);
    }
}

impl BlueprintAuthorForm {
    pub fn slot_panel(&self) -> eui::WidgetId {
        self.template.id("slot-panel").unwrap()
    }
}
impl LibrarySourceView {
    pub fn slot_panel(&self) -> eui::WidgetId {
        self.template.id("slot-panel").unwrap()
    }
}

fn set_library_navigation(template: &TemplateInstance, ui: &mut DeclarativeUi, enabled: bool) {
    crate::form_projection::button(
        ui.runtime_mut().scene_mut(),
        template.id("library-open").unwrap(),
        enabled,
    );
}

impl BlueprintAuthorForm {
    pub fn set_library_navigation(&self, ui: &mut DeclarativeUi, enabled: bool) {
        set_library_navigation(&self.template, ui, enabled)
    }
}
impl LibrarySourceView {
    pub fn set_library_navigation(&self, ui: &mut DeclarativeUi, enabled: bool) {
        set_library_navigation(&self.template, ui, enabled)
    }
}

impl BlueprintAuthorForm {
    pub fn disable_host_controls(&self, ui: &mut DeclarativeUi) {
        use crate::form_projection as projection;
        let scene = ui.runtime_mut().scene_mut();
        for key in [
            "library-refresh",
            "library-use",
            "library-extract",
            "library-open",
            "slot-refresh",
        ] {
            projection::button(scene, self.template.id(key).unwrap(), false);
        }
        projection::update::<TextInput>(
            scene,
            self.template.id("library-name").unwrap(),
            |w| !w.is_read_only(),
            |w| w.set_read_only(true),
        );
        projection::label(
            scene,
            self.template.id("library-status").unwrap(),
            "蓝图库仅保存共享代码；实例参数在使用此库的宿主资源中编辑。",
        );
    }
}

impl BlueprintAuthorForm {
    pub fn has_composition(&self, scene: &eui::UiScene) -> bool {
        self.complex
            .as_ref()
            .is_some_and(|complex| complex.has_composition(scene))
            || std::iter::once(self.template.id("member-name"))
                .chain(std::iter::once(self.template.id("member-capacity")))
                .chain(std::iter::once(self.template.id("member-initial")))
                .chain(self.rows.iter().map(|(_, _, row)| row.id("row-name")))
                .flatten()
                .any(|id| {
                    scene
                        .with_widget(id, |w| {
                            w.as_any()
                                .downcast_ref::<TextInput>()
                                .is_some_and(|input| !input.preedit().is_empty())
                        })
                        .unwrap_or(false)
                })
    }
    pub fn source_has_composition(&self, scene: &eui::UiScene) -> bool {
        source_has_composition(&self.template, scene)
    }
    pub fn retire_source_composition(&self, scene: &mut eui::UiScene) {
        retire_source_composition(&self.template, scene);
    }
}
impl LibrarySourceView {
    pub fn source_has_composition(&self, scene: &eui::UiScene) -> bool {
        source_has_composition(&self.template, scene)
    }
    pub fn retire_source_composition(&self, scene: &mut eui::UiScene) {
        retire_source_composition(&self.template, scene);
    }
}
fn source_has_composition(template: &TemplateInstance, scene: &eui::UiScene) -> bool {
    scene
        .with_widget(template.id("library-name").unwrap(), |w| {
            w.as_any()
                .downcast_ref::<TextInput>()
                .is_some_and(|input| !input.preedit().is_empty())
        })
        .unwrap_or(false)
}

fn retire_source_composition(template: &TemplateInstance, scene: &mut eui::UiScene) {
    if let Some(id) = template.id("library-name") {
        scene.retire_widget_edit_session(id, true);
    }
}
