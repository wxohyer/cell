//! `BlueprintAuthorForm` 的选项刷新、复杂表单行安装、UI 同步与动作请求构造。

use super::*;
use crate::blueprint_theme::BlueprintTypePalette;

impl BlueprintAuthorForm {
    pub fn context(&self) -> DeclarationContext {
        self.context
    }
    pub(crate) fn member_variable_control_id(&self, key: &str) -> Option<eui::WidgetId> {
        self.template.id(key)
    }
    pub(crate) fn member_function_control_id(&self, key: &str) -> Option<eui::WidgetId> {
        self.template.id(key)
    }
    pub(crate) fn port_control_id(
        &self,
        output: bool,
        index: usize,
        key: &str,
    ) -> Option<eui::WidgetId> {
        self.rows
            .iter()
            .find(|(side, position, _)| *side == output && *position == index)?
            .2
            .id(key)
    }
    pub fn rebuild(&mut self, theme: &Theme) -> WidgetRef {
        self.template = self.layout.template().with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("members rebuild")
        });
        self.rows.clear();
        self.template.take_root()
    }
    pub(super) fn refresh_choices(&mut self) {
        if !matches!(
            self.layout,
            FormLayout::MemberVariable
                | FormLayout::MemberDefault
                | FormLayout::MemberFunction { .. }
        ) {
            self.member_tree = crate::hierarchy::member_roots(self.context, &self.definition);
            let allowed: &[&str] = match self.layout {
                FormLayout::Functions => &["函数", "异步任务"],
                FormLayout::Variables => &["实例变量", "图局部变量", "函数"],
                _ => &["函数", "异步任务", "实例变量", "图局部变量"],
            };
            self.member_tree
                .retain(|root| allowed.contains(&root.label.as_str()));
        }
        self.types = if matches!(
            self.layout,
            FormLayout::MemberVariable
                | FormLayout::MemberDefault
                | FormLayout::MemberFunction { .. }
        ) {
            PANEL_TYPES
                .iter()
                .map(|&(name, ty)| (name.into(), ty))
                .collect()
        } else {
            [
                ("布尔", PinType::Boolean),
                ("整数", PinType::Integer),
                ("数值", PinType::Number),
                ("字符串", PinType::String),
                ("文本", PinType::Text),
                ("名称", PinType::Name),
                ("颜色", PinType::Color),
                ("向量", PinType::Vector),
                ("对象", PinType::Object),
                ("运行句柄", PinType::Handle),
                ("资源", PinType::Resource),
            ]
            .into_iter()
            .map(|(s, t)| (s.into(), t))
            .collect()
        };
        self.types.extend(
            self.definition
                .types
                .iter()
                .map(|t| (t.name.clone(), PinType::NamedType(t.id))),
        );
        if matches!(
            self.category,
            MemberCategory::Variable
                | MemberCategory::Local
                | MemberCategory::Function
                | MemberCategory::Task
        ) {
            for library in &self.definition.library_imports {
                self.types.extend(library.library.types.iter().map(|ty| {
                    (
                        format!(
                            "{} {} / {}",
                            library.library.name, library.library.version, ty.name
                        ),
                        PinType::LibraryType {
                            import: library.id,
                            type_id: ty.id,
                        },
                    )
                }));
            }
            for outer in &self.definition.imports {
                for library in &outer.signature.required_library_types {
                    self.types.extend(library.library.types.iter().map(|ty| {
                        (
                            format!(
                                "{} / {} {} / {}",
                                outer.name, library.library.name, library.library.version, ty.name
                            ),
                            PinType::ImportedLibraryType {
                                import: outer.id,
                                library: library.id,
                                type_id: ty.id,
                            },
                        )
                    }));
                }
            }
        }
        if matches!(
            self.category,
            MemberCategory::Function | MemberCategory::Task | MemberCategory::Local
        ) {
            for import in &self.definition.imports {
                self.types.extend(
                    import
                        .signature
                        .required_types
                        .iter()
                        .chain(
                            import
                                .signature
                                .required_import_types
                                .iter()
                                .flat_map(|contract| &contract.types),
                        )
                        .map(|ty| {
                            (
                                format!("{} / {}", import.name, ty.name),
                                PinType::ImportedType {
                                    import: import.id,
                                    type_id: ty.id,
                                },
                            )
                        }),
                );
            }
        }
        self.choices.clear();
        let doc = self.context.asset.into_raw();
        let def = self.definition.id;
        match self.category {
            MemberCategory::Function | MemberCategory::Task => {
                for item in &self.definition.interfaces {
                    if item.kind
                        != if self.category == MemberCategory::Function {
                            InterfaceKind::Function
                        } else {
                            InterfaceKind::Task
                        }
                    {
                        continue;
                    }
                    let row = |p: &PortDeclaration| RowDraft {
                        name: p.name.clone(),
                        ty: p.data_type,
                        reference: Some(blueprint_editor::behavior::declaration_port_ref(
                            doc,
                            def,
                            "interfaces",
                            item.id,
                            p.id,
                        )),
                    };
                    self.choices.push((
                        item.name.clone(),
                        Draft {
                            pure: item.purity == FunctionPurity::Pure,
                            visibility: item.visibility,
                            target: Some(blueprint_editor::behavior::member_ref(
                                doc,
                                def,
                                "interfaces",
                                item.id,
                            )),
                            name: item.name.clone(),
                            inputs: item.inputs.iter().map(row).collect(),
                            outputs: item.outputs.iter().map(row).collect(),
                            ..Default::default()
                        },
                    ));
                }
            }
            MemberCategory::Variable => {
                for item in &self.definition.variables {
                    self.choices.push((
                        item.name.clone(),
                        Draft {
                            target: Some(blueprint_editor::behavior::member_ref(
                                doc,
                                def,
                                "variables",
                                item.id,
                            )),
                            name: item.name.clone(),
                            ty: item.data_type,
                            initial: scalar_text(&item.default).unwrap_or_default(),
                            original: Some(item.default.clone()),
                            ..Default::default()
                        },
                    ));
                }
            }
            MemberCategory::Local => {
                if let Some(graph) = self.context.graph
                    && let Some(g) = self.definition.graphs.iter().find(|g| g.id == graph)
                {
                    for item in &g.locals {
                        self.choices.push((
                            item.name.clone(),
                            Draft {
                                target: Some(blueprint_editor::local_authoring::local_ref(
                                    doc, def, graph, item.id,
                                )),
                                name: item.name.clone(),
                                ty: item.data_type,
                                initial: scalar_text(&item.default).unwrap_or_default(),
                                original: Some(item.default.clone()),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
            _ => {
                for item in &self.definition.types {
                    let mut draft = Draft {
                        target: Some(blueprint_editor::type_authoring::type_ref(
                            doc, def, item.id,
                        )),
                        name: item.name.clone(),
                        ..Default::default()
                    };
                    match (&item.body, self.category) {
                        (
                            TypeDeclarationKind::Array {
                                element, max_items, ..
                            },
                            MemberCategory::Array,
                        ) => {
                            draft.ty = *element;
                            draft.capacity = max_items.to_string();
                        }
                        (TypeDeclarationKind::Struct { fields }, MemberCategory::Struct) => {
                            draft.inputs = fields
                                .iter()
                                .map(|f| RowDraft {
                                    name: f.name.clone(),
                                    ty: f.data_type,
                                    reference: Some(blueprint_editor::type_authoring::member_ref(
                                        doc, def, item.id, "fields", f.id,
                                    )),
                                })
                                .collect();
                        }
                        (TypeDeclarationKind::Enum { variants }, MemberCategory::Enum) => {
                            draft.inputs = variants
                                .iter()
                                .map(|v| RowDraft {
                                    name: v.name.clone(),
                                    ty: PinType::Integer,
                                    reference: Some(blueprint_editor::type_authoring::member_ref(
                                        doc, def, item.id, "variants", v.id,
                                    )),
                                })
                                .collect();
                        }
                        _ => continue,
                    }
                    self.choices.push((item.name.clone(), draft));
                }
            }
        }
    }
    pub fn install_rows(&mut self, ui: &mut DeclarativeUi) {
        if matches!(
            self.layout,
            FormLayout::MemberVariable
                | FormLayout::MemberDefault
                | FormLayout::MemberFunction { .. }
        ) {
            let scene = ui.runtime_mut().scene_mut();
            for (caption, field) in [
                ("member-name-label", "member-name"),
                ("member-type-label", "member-type"),
                ("member-initial-label", "member-initial"),
            ] {
                let label = scene.with_widget_mut_preserving_structure(
                    match self.template.id(caption) {
                        Some(caption) => caption,
                        None => continue,
                    },
                    |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Label>()
                            .unwrap()
                            .field_label()
                    },
                );
                if let Some(label) = label {
                    scene.with_widget_mut_preserving_structure(
                        self.template.id(field).unwrap(),
                        |widget| widget.set_field_label(label),
                    );
                }
            }
        }
        let theme = ui.theme();
        let row_template = match self.layout {
            FormLayout::MemberFunction { .. } => &MEMBER_FUNCTION_ROW,
            _ => &ROW,
        };
        for (output, values) in [(false, &self.draft.inputs), (true, &self.draft.outputs)] {
            for index in 0..values.len() {
                let mut row = row_template.with(|p| {
                    p.instantiate(&eui::WidgetFactoryRegistry::new(), &theme)
                        .expect("member row")
                });
                let root = row.take_root();
                let parent = self
                    .template
                    .id(if output {
                        "member-outputs"
                    } else {
                        "member-inputs"
                    })
                    .unwrap();
                ui.runtime_mut().scene_mut().with_widget_mut(parent, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::VBox>()
                        .unwrap()
                        .add_child(root);
                });
                self.rows.push((output, index, row));
            }
        }
        self.install_complex(ui);
    }
    pub(crate) fn rebuild_port_rows(&mut self, ui: &mut DeclarativeUi) {
        for key in ["member-inputs", "member-outputs"] {
            if let Some(id) = self.template.id(key) {
                ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                    let container = widget.as_any_mut().downcast_mut::<eui::VBox>().unwrap();
                    let old = container
                        .children()
                        .iter()
                        .map(|child| child.id())
                        .collect::<Vec<_>>();
                    for child in old {
                        container.remove_child(child);
                    }
                });
            }
        }
        self.rows.clear();
        self.install_rows(ui);
    }
    pub(super) fn install_complex(&mut self, ui: &mut DeclarativeUi) {
        let is_complex = matches!(
            self.category,
            MemberCategory::Variable | MemberCategory::Local
        ) && matches!(
            self.draft.ty,
            PinType::NamedType(_)
                | PinType::ImportedType { .. }
                | PinType::LibraryType { .. }
                | PinType::ImportedLibraryType { .. }
        );
        if !is_complex {
            self.complex = None;
            self.complex_error = None;
            return;
        }
        if self.category == MemberCategory::Local && self.context.graph.is_none() {
            self.complex_error = Some("局部变量需要选择真实图".into());
            return;
        }
        let theme = ui.theme();
        let root = if let Some(complex) = &mut self.complex {
            complex.rebuild_view(&theme)
        } else {
            let value = match self.resolved_default() {
                Ok(value) => value,
                Err(error) => {
                    self.complex_error = Some(error);
                    return;
                }
            };
            let target = self.draft.target.clone().unwrap_or_else(|| {
                if self.category == MemberCategory::Local {
                    graph_semantic_ref(
                        self.context.asset.into_raw(),
                        GraphTarget::Definition {
                            definition: self.definition.id,
                            graph: self.context.graph.expect("local scope validated"),
                        },
                    )
                } else {
                    blueprint_editor::behavior::definition_ref(
                        self.context.asset.into_raw(),
                        self.definition.id,
                    )
                }
            });
            let entry = crate::slot_inspector::SlotEntry {
                target,
                label: self.draft.name.clone(),
                editor: crate::slot_inspector::SlotEditorKind::Value {
                    ty: self.draft.ty,
                    value,
                    types: match self.default_types() {
                        Ok(types) => types,
                        Err(error) => {
                            self.complex_error = Some(error);
                            return;
                        }
                    },
                },
            };
            match crate::slot_inspector::SlotInspector::new(vec![entry], &theme) {
                Ok((root, mut complex)) => {
                    complex.set_declaration_mode();
                    self.complex = Some(complex);
                    root
                }
                Err(error) => {
                    self.complex_error = Some(error);
                    return;
                }
            }
        };
        self.complex_error = None;
        let Some(panel_id) = self.template.id("member-complex-editor") else {
            return;
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(panel_id, |widget| {
                let panel = widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap();
                let old = panel.children().map(|child| child.id()).collect::<Vec<_>>();
                for id in old {
                    panel.remove_child(id);
                }
                panel
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .expect("validated complex default editor");
            });
    }
    fn type_options(&self) -> Vec<SelectOption> {
        self.types
            .iter()
            .enumerate()
            .map(|(index, (name, ty))| {
                let option = SelectOption::new(index.to_string(), name);
                if self.category == MemberCategory::Enum {
                    // Enum items have a name but no typed value slot.
                    option
                } else {
                    option.with_marker(BlueprintTypePalette::marker(*ty))
                }
            })
            .collect()
    }

    pub fn sync(&self, ui: &mut DeclarativeUi, enabled: bool, status: &str) {
        use crate::form_projection as projection;
        let signature_enabled = enabled && !self.public_function_signature();
        let scene = ui.runtime_mut().scene_mut();
        if let Some(id) = self.template.id("member-open-graph") {
            projection::button(scene, id, self.selected_member_graph().is_some());
        }
        if let Some(id) = self.template.id("member-tree") {
            let selected = self
                .member_tree
                .iter()
                .flat_map(|root| &root.children)
                .find_map(|row| {
                    crate::hierarchy::member_selection(self.context, &self.definition, &row.key)
                        .filter(|choice| {
                            choice.category == self.category && choice.target == self.draft.target
                        })
                        .map(|_| row.key.clone())
                });
            let keys = selected.iter().cloned().collect::<Vec<_>>();
            projection::update::<TreeView>(
                scene,
                id,
                |tree| {
                    !tree_rows_equal(tree.roots(), &self.member_tree)
                        || tree.selected_keys() != keys
                        || tree.primary_key() != selected.as_deref()
                },
                |tree| {
                    if !tree_rows_equal(tree.roots(), &self.member_tree) {
                        tree.set_roots(self.member_tree.clone());
                    }
                    tree.set_selected_keys(&keys, selected.as_deref());
                },
            );
        }
        if let Some(id) = self.template.id("member-pure") {
            let enabled = enabled && self.category == MemberCategory::Function;
            projection::update::<eui::Checkbox>(
                scene,
                id,
                |w| w.is_checked() != self.draft.pure || w.is_enabled() != enabled,
                |w| {
                    w.set_checked(self.draft.pure);
                    w.set_enabled(enabled);
                },
            );
        }
        if let Some(id) = self.template.id("member-visibility") {
            projection::select(
                scene,
                id,
                vec![
                    SelectOption::new("public", "公开"),
                    SelectOption::new("private", "私有"),
                ],
                Some(usize::from(
                    self.draft.visibility == InterfaceVisibility::Private,
                )),
                signature_enabled
                    && matches!(
                        self.category,
                        MemberCategory::Function | MemberCategory::Task
                    ),
            );
        }
        if let Some(id) = self.template.id("member-type") {
            projection::select(
                scene,
                id,
                self.type_options(),
                self.types.iter().position(|(_, ty)| *ty == self.draft.ty),
                enabled,
            );
        }
        for (key, options, selected) in [
            (
                "member-category",
                self.categories()
                    .iter()
                    .map(|c| c.label().to_string())
                    .collect::<Vec<_>>(),
                self.categories().iter().position(|c| *c == self.category),
            ),
            (
                "member-existing",
                std::iter::once("新建声明".into())
                    .chain(self.choices.iter().map(|(name, _)| name.clone()))
                    .collect(),
                Some(self.selected),
            ),
        ] {
            let Some(id) = self.template.id(key) else {
                continue;
            };
            let mut options: Vec<_> = options
                .into_iter()
                .enumerate()
                .map(|(i, s)| SelectOption::new(i.to_string(), s))
                .collect();
            if key == "member-category"
                && self.context.graph.is_none()
                && let Some(index) = self
                    .categories()
                    .iter()
                    .position(|c| *c == MemberCategory::Local)
            {
                options[index] = options[index].clone().with_disabled(true);
            }
            projection::select(
                scene,
                id,
                options,
                selected,
                enabled || matches!(key, "member-category" | "member-existing"),
            );
        }
        if let Some(id) = self.template.id("member-scope") {
            let scope = match self.category {
                MemberCategory::Variable => "实例变量 · 属于当前蓝图定义，实例各自持有值",
                MemberCategory::Local => "图局部变量 · 仅在当前图内可见",
                MemberCategory::Function => "函数参数 · 调用时提供输入；签名无作者默认值",
                _ => "蓝图声明 · 当前定义",
            };
            projection::label(scene, id, scope);
        }
        let scalar_default = matches!(
            self.draft.ty,
            PinType::Boolean
                | PinType::Integer
                | PinType::Number
                | PinType::String
                | PinType::Text
                | PinType::Name
                | PinType::Color
                | PinType::Vector
        );
        let scalar_default = if self.layout == FormLayout::MemberDefault {
            self.sync_default_controls(scene, enabled)
        } else {
            scalar_default
        };
        if let Some(id) = self.template.id("member-initial-visible") {
            use eui::WidgetExt;
            let visibility = if scalar_default {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            };
            projection::update::<eui::Visibility>(
                scene,
                id,
                |w| w.visibility() != visibility,
                |w| w.set_visibility(visibility),
            );
        }
        for (key, value) in [
            ("member-name", &self.draft.name),
            ("member-capacity", &self.draft.capacity),
            ("member-initial", &self.draft.initial),
        ] {
            let Some(id) = self.template.id(key) else {
                continue;
            };
            let read_only = !enabled
                || key == "member-initial"
                    && !matches!(
                        self.category,
                        MemberCategory::Variable | MemberCategory::Local
                    )
                || key == "member-initial" && !scalar_default;
            projection::input(scene, id, value, read_only);
        }
        for (heading, rows) in [
            ("member-inputs-heading", &self.draft.inputs),
            ("member-outputs-heading", &self.draft.outputs),
        ] {
            if let Some(id) = self.template.id(heading) {
                use eui::WidgetExt;
                let visibility = if rows.is_empty() {
                    eui::WidgetVisibility::Collapsed
                } else {
                    eui::WidgetVisibility::Visible
                };
                projection::update::<eui::Visibility>(
                    scene,
                    id,
                    |w| w.visibility() != visibility,
                    |w| w.set_visibility(visibility),
                );
            }
        }
        for (output, index, row) in &self.rows {
            let draft = if *output {
                &self.draft.outputs[*index]
            } else {
                &self.draft.inputs[*index]
            };
            projection::input(
                scene,
                row.id("row-name").unwrap(),
                &draft.name,
                !signature_enabled,
            );
            projection::select(
                scene,
                row.id("row-type").unwrap(),
                self.type_options(),
                self.types.iter().position(|(_, t)| *t == draft.ty),
                signature_enabled && self.category != MemberCategory::Enum,
            );
            projection::button(scene, row.id("row-remove").unwrap(), signature_enabled);
            for (key, allowed) in [
                ("row-up", *index > 0),
                (
                    "row-down",
                    *index + 1
                        < if *output {
                            self.draft.outputs.len()
                        } else {
                            self.draft.inputs.len()
                        },
                ),
            ] {
                if let Some(id) = row.id(key) {
                    projection::button(scene, id, signature_enabled && allowed);
                }
            }
        }
        for key in [
            "member-apply",
            "member-delete",
            "member-cancel",
            "member-add-input",
            "member-add-output",
        ] {
            let Some(id) = self.template.id(key) else {
                continue;
            };
            let enabled = (enabled || key == "member-cancel")
                && match key {
                    "member-delete" => self.draft.target.is_some(),
                    "member-add-output" => {
                        signature_enabled
                            && matches!(
                                self.category,
                                MemberCategory::Function | MemberCategory::Task
                            )
                            && self.draft.outputs.len() < 256
                    }
                    "member-add-input" => {
                        signature_enabled
                            && matches!(
                                self.category,
                                MemberCategory::Function
                                    | MemberCategory::Task
                                    | MemberCategory::Struct
                                    | MemberCategory::Enum
                            )
                            && self.draft.inputs.len() < 256
                    }
                    _ => true,
                };
            if key == "member-apply" && self.layout == FormLayout::MemberDefault {
                // Let InputNumber finish its text buffer on blur before the button activates.
                projection::update::<eui::Button>(
                    scene,
                    id,
                    |w| w.is_enabled() != enabled,
                    |w| w.set_enabled(enabled),
                );
            } else {
                projection::button(scene, id, enabled);
            }
        }
        let status_id = self.template.id("member-status").unwrap();
        let status = self.complex_error.as_deref().unwrap_or(status);
        if matches!(
            self.layout,
            FormLayout::MemberVariable | FormLayout::MemberDefault
        ) {
            projection::update::<eui::Typography>(
                scene,
                status_id,
                |widget| widget.text_content() != status,
                |widget| widget.set_text(status),
            );
        } else {
            projection::label(scene, status_id, status);
        }
        if let Some(complex) = &self.complex {
            complex.sync(
                ui,
                enabled,
                "在此编辑嵌套值；点击下方“确认修改”一次提交声明。",
            );
        }
    }
    pub fn is_navigation(&self, action: &UiAction) -> bool {
        if self.template.id("member-tree") == Some(action.source)
            && matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::Activated
            )
        {
            return true;
        }
        self.complex
            .as_ref()
            .is_some_and(|complex| complex.is_navigation(action))
            || action.kind == UiActionKind::SelectionChanged
                && ["member-category", "member-existing"]
                    .iter()
                    .any(|id| self.template.id(id) == Some(action.source))
            || action.kind == UiActionKind::Activated
                && self.template.id("member-cancel") == Some(action.source)
    }
    pub fn action(&mut self, action: &UiAction) -> Result<Option<MemberFormEvent>, String> {
        if self.template.id("member-open-graph") == Some(action.source)
            && action.kind == UiActionKind::Activated
        {
            return Ok(self.selected_member_graph().map(MemberFormEvent::OpenGraph));
        }
        if action.kind == UiActionKind::Activated {
            let movement = self.rows.iter().find_map(|(output, index, row)| {
                if row.id("row-up") == Some(action.source) {
                    index.checked_sub(1).map(|next| (*output, *index, next))
                } else if row.id("row-down") == Some(action.source) {
                    Some((*output, *index, *index + 1))
                } else {
                    None
                }
            });
            if let Some((output, from, to)) = movement {
                return self.reorder_port(self.context, output, from, to).map(Some);
            }
        }
        if self.template.id("member-pure") == Some(action.source)
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = &action.value
        {
            if self.category != MemberCategory::Function {
                return Err("异步任务不能标记为纯函数".into());
            }
            self.draft.pure = *value;
            self.dirty = true;
            return Ok(Some(MemberFormEvent::Changed));
        }
        if self.template.id("member-visibility") == Some(action.source)
            && action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            } = &action.value
        {
            self.draft.visibility = match value.as_str() {
                "public" => InterfaceVisibility::Public,
                "private" => InterfaceVisibility::Private,
                _ => return Err("函数可见性选项已失效".into()),
            };
            self.dirty = true;
            return Ok(Some(MemberFormEvent::Changed));
        }
        if self.template.id("member-tree") == Some(action.source)
            && matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::Activated
            )
        {
            if let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
                && let Some(selection) =
                    crate::hierarchy::member_selection(self.context, &self.definition, key)
            {
                if action.kind == UiActionKind::Activated
                    && let Some(graph) = selection.graph
                {
                    return Ok(Some(MemberFormEvent::OpenGraph(graph)));
                }
                return self.select_member(&selection).map(Some);
            }
            return Ok(None);
        }
        if self.layout == FormLayout::MemberDefault
            && let Some(event) = self.default_value_action(action)?
        {
            return Ok(Some(event));
        }
        if let Some(complex) = &mut self.complex
            && let Some(event) = complex.action(action)?
        {
            self.dirty = true;
            return Ok(Some(if complex.needs_rebuild() {
                MemberFormEvent::Rebuild
            } else {
                let _ = event; // Slot 确认只暂存当前声明草稿。
                MemberFormEvent::Changed
            }));
        }
        let choice = match &action.value {
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } if action.kind == UiActionKind::SelectionChanged => key.parse::<usize>().ok(),
            _ => None,
        };
        for (key, value) in [
            ("member-name", &mut self.draft.name),
            ("member-capacity", &mut self.draft.capacity),
            ("member-initial", &mut self.draft.initial),
        ] {
            if self.template.id(key) == Some(action.source)
                && action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Text(text) = &action.value
            {
                if text.len() > 1024 {
                    return Err("输入超过 1024 字符预算".into());
                }
                *value = text.clone();
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Changed));
            }
        }
        if let Some(index) = choice {
            if self.template.id("member-category") == Some(action.source) {
                let category = *self.categories().get(index).ok_or("声明类别已失效")?;
                if category == MemberCategory::Local && self.context.graph.is_none() {
                    return Err("局部变量需要选择真实图".into());
                }
                self.category = category;
                self.refresh_choices();
                self.selected = 0;
                self.draft = Draft::default();
                self.complex = None;
                self.complex_error = None;
                self.dirty = false;
                return Ok(Some(MemberFormEvent::Rebuild));
            }
            if self.template.id("member-existing") == Some(action.source) {
                self.draft = if index == 0 {
                    Draft::default()
                } else {
                    self.choices.get(index - 1).ok_or("声明已失效")?.1.clone()
                };
                self.selected = index;
                self.complex = None;
                self.complex_error = None;
                self.dirty = false;
                return Ok(Some(MemberFormEvent::Rebuild));
            }
            if self.template.id("member-type") == Some(action.source) {
                let next_type = self.types.get(index).ok_or("类型已失效")?.1;
                if next_type == self.draft.ty {
                    return Ok(None);
                }
                let was_complex = self.complex.is_some();
                if matches!(
                    self.category,
                    MemberCategory::Variable | MemberCategory::Local
                ) {
                    let next_value = if self.draft.target.is_some() {
                        let current = self.resolved_default()?;
                        convert_default(&current, self.draft.ty, next_type)
                            .ok_or_else(|| "默认值不能安全转换到所选类型；原值未改变".to_string())?
                    } else {
                        crate::slot_inspector::default_value(&self.default_types()?, next_type, 0)?
                    };
                    self.draft.initial = scalar_text(&next_value).unwrap_or_default();
                }
                self.draft.ty = next_type;
                self.complex = None;
                self.complex_error = None;
                self.dirty = true;
                return Ok(Some(
                    if was_complex
                        || matches!(
                            next_type,
                            PinType::NamedType(_)
                                | PinType::ImportedType { .. }
                                | PinType::LibraryType { .. }
                                | PinType::ImportedLibraryType { .. }
                        )
                    {
                        MemberFormEvent::Rebuild
                    } else {
                        MemberFormEvent::Changed
                    },
                ));
            }
        }
        for (output, index, row) in &self.rows {
            let values = if *output {
                &mut self.draft.outputs
            } else {
                &mut self.draft.inputs
            };
            if row.id("row-name") == Some(action.source)
                && action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Text(text) = &action.value
            {
                if text.len() > 1024 {
                    return Err("成员名称超出预算".into());
                }
                values[*index].name = text.clone();
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Changed));
            }
            if row.id("row-type") == Some(action.source)
                && let Some(i) = choice
            {
                values[*index].ty = self.types.get(i).ok_or("类型已失效")?.1;
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Changed));
            }
            if row.id("row-remove") == Some(action.source) && action.kind == UiActionKind::Activated
            {
                values.remove(*index);
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Rebuild));
            }
        }
        if action.kind != UiActionKind::Activated {
            return Ok(None);
        }
        if self.template.id("member-cancel") == Some(action.source) {
            self.cancel_draft_model();
            return Ok(Some(MemberFormEvent::Rebuild));
        }
        for (key, output) in [("member-add-input", false), ("member-add-output", true)] {
            if self.template.id(key) == Some(action.source) {
                self.append_member_row(output)?;
                return Ok(Some(MemberFormEvent::Rebuild));
            }
        }
        if self.template.id("member-apply") == Some(action.source) {
            return self
                .request(false)
                .map(|r| Some(MemberFormEvent::Submit(r)));
        }
        if self.template.id("member-delete") == Some(action.source) {
            return self.request(true).map(|r| Some(MemberFormEvent::Submit(r)));
        }
        Ok(None)
    }
    /// Operation for the selected declaration only. Unsupported categories must
    /// not disable other drafts in the same panel.
    pub fn declaration_operation(&self, delete: bool) -> &'static str {
        let exists = self.draft.target.is_some();
        match self.category {
            MemberCategory::Function | MemberCategory::Task => {
                if delete {
                    INTERFACE_DELETE
                } else if exists {
                    "behavior.interface_set"
                } else if self.category == MemberCategory::Task {
                    TASK_CREATE
                } else {
                    FUNCTION_CREATE
                }
            }
            MemberCategory::Variable => {
                if delete {
                    VARIABLE_DELETE
                } else if exists {
                    VARIABLE_SET
                } else {
                    VARIABLE_CREATE
                }
            }
            MemberCategory::Local => {
                if delete {
                    LOCAL_DELETE
                } else if exists {
                    LOCAL_SET
                } else {
                    LOCAL_CREATE
                }
            }
            _ => {
                if delete {
                    "behavior.type_delete"
                } else if exists {
                    "behavior.type_set"
                } else {
                    "behavior.type_create"
                }
            }
        }
    }

    pub(crate) fn request(&self, delete: bool) -> Result<AuthorMemberRequest, String> {
        if self.category == MemberCategory::Local && self.context.graph.is_none() {
            return Err("局部变量需要选择真实图".into());
        }
        let doc = self.context.asset.into_raw();
        let def = self.definition.id;
        let exists = self.draft.target.is_some();
        let target = self.draft.target.clone().unwrap_or_else(|| {
            if self.category == MemberCategory::Local {
                graph_semantic_ref(
                    doc,
                    GraphTarget::Definition {
                        definition: def,
                        graph: self.context.graph.expect("local graph validated"),
                    },
                )
            } else {
                blueprint_editor::behavior::definition_ref(doc, def)
            }
        });
        let operation = self.declaration_operation(delete);
        if delete {
            if !exists {
                return Err("请先选择现有声明".into());
            }
            return Ok(AuthorMemberRequest {
                target,
                operation: name(operation),
                arguments: Default::default(),
            });
        }
        if self.draft.name.trim().is_empty() {
            return Err("请填写名称".into());
        }
        let mut arguments: BTreeMap<_, _> = [(
            name("behavior.name"),
            SemanticValue::Text(self.draft.name.clone()),
        )]
        .into();
        if matches!(
            self.category,
            MemberCategory::Function | MemberCategory::Task
        ) {
            if self.category == MemberCategory::Function {
                arguments.insert(name("behavior.pure"), SemanticValue::Bool(self.draft.pure));
            }
            arguments.insert(
                name("behavior.visibility"),
                SemanticValue::Text(
                    match self.draft.visibility {
                        InterfaceVisibility::Public => "public",
                        InterfaceVisibility::Private => "private",
                    }
                    .into(),
                ),
            );
        }
        let row_value = |row: &RowDraft, reference_key: &str, typed: bool| {
            let mut value: BTreeMap<_, _> =
                [(name("behavior.name"), SemanticValue::Text(row.name.clone()))].into();
            if typed {
                value.insert(
                    name("behavior.type"),
                    blueprint_editor::public_interface::pin_type_semantic(row.ty),
                );
            }
            if let Some(reference) = &row.reference {
                value.insert(
                    name(reference_key),
                    SemanticValue::Reference(Box::new(reference.clone())),
                );
            } else if exists
                && matches!(
                    self.category,
                    MemberCategory::Function | MemberCategory::Task
                )
            {
                // Omitted references support older callers that update by name.
                // A freshly added row must not inherit a deleted same-name port.
                value.insert(name(reference_key), SemanticValue::Null);
            }
            SemanticValue::Object(value)
        };
        match self.category {
            MemberCategory::Function | MemberCategory::Task => {
                if exists {
                    arguments.insert(
                        name("behavior.kind"),
                        SemanticValue::Text(
                            if self.category == MemberCategory::Task {
                                "task"
                            } else {
                                "function"
                            }
                            .into(),
                        ),
                    );
                }
                // Every declaration layout submits the whole signature, including
                // empty lists. The acceptance check verifies both sides by identity.
                for (key, rows) in [
                    ("behavior.inputs", &self.draft.inputs),
                    ("behavior.outputs", &self.draft.outputs),
                ] {
                    arguments.insert(
                        name(key),
                        SemanticValue::List(
                            rows.iter()
                                .map(|r| row_value(r, "behavior.port", true))
                                .collect(),
                        ),
                    );
                }
            }
            MemberCategory::Variable => {
                arguments.insert(
                    name("behavior.type"),
                    blueprint_editor::public_interface::pin_type_semantic(self.draft.ty),
                );
                let value = self.resolved_default()?;
                arguments.insert(
                    name("behavior.value"),
                    blueprint_editor::behavior::author_value_semantic(&value),
                );
            }
            MemberCategory::Local => {
                arguments.insert(
                    name("behavior.type"),
                    blueprint_editor::public_interface::pin_type_semantic(self.draft.ty),
                );
                // 按 ID 加载已有字面默认值；标量变化与名称/类型变化合并为一次 Project Command。
                let type_changed = self
                    .choices
                    .iter()
                    .find(|(_, draft)| draft.target == self.draft.target)
                    .is_some_and(|(_, draft)| draft.ty != self.draft.ty);
                if !exists
                    || type_changed
                    || self.draft.original.as_ref().and_then(scalar_text).as_ref()
                        != Some(&self.draft.initial)
                {
                    let value = self.resolved_default()?;
                    arguments.insert(
                        name("behavior.value"),
                        blueprint_editor::behavior::author_value_semantic(&value),
                    );
                }
            }
            MemberCategory::Array => {
                let capacity = self
                    .draft
                    .capacity
                    .parse::<i64>()
                    .ok()
                    .filter(|v| (1..=4096).contains(v))
                    .ok_or("数组容量必须是 1–4096 的整数")?;
                arguments.insert(name("behavior.kind"), SemanticValue::Text("array".into()));
                arguments.insert(
                    name("behavior.element"),
                    blueprint_editor::public_interface::pin_type_semantic(self.draft.ty),
                );
                arguments.insert(name("behavior.max_items"), SemanticValue::Integer(capacity));
            }
            MemberCategory::Struct => {
                arguments.insert(name("behavior.kind"), SemanticValue::Text("struct".into()));
                arguments.insert(
                    name("behavior.fields"),
                    SemanticValue::List(
                        self.draft
                            .inputs
                            .iter()
                            .map(|r| row_value(r, "behavior.field", true))
                            .collect(),
                    ),
                );
            }
            MemberCategory::Enum => {
                arguments.insert(name("behavior.kind"), SemanticValue::Text("enum".into()));
                arguments.insert(
                    name("behavior.variants"),
                    SemanticValue::List(
                        self.draft
                            .inputs
                            .iter()
                            .map(|r| row_value(r, "behavior.variant", false))
                            .collect(),
                    ),
                );
            }
        }
        Ok(AuthorMemberRequest {
            target,
            operation: name(operation),
            arguments,
        })
    }
}
