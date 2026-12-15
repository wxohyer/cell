//! `BlueprintAuthorForm` 的提交状态流转、成员选择、构造器与草稿取消生命周期。

use super::*;

impl BlueprintAuthorForm {
    /// 仅冻结此可丢弃草稿；原来源的接受回执由 Host 单独提供，分派本身不能清除草稿。
    pub fn mark_submitted(&mut self, request: &AuthorMemberRequest) {
        self.submitted = Some(SubmittedDraft {
            context: self.context,
            definition: self.definition.clone(),
            request: request.clone(),
            category: self.category,
            draft: self.draft.clone(),
        });
    }

    pub fn reject_submission(&mut self) {
        self.submitted = None;
    }

    /// 仅消费原命令确认的同值结果。新的本地草稿仍由用户决定是否提交。
    pub fn finish_unchanged_submission(&mut self, before: DeclarationContext) {
        if self
            .submitted
            .as_ref()
            .is_some_and(|submitted| submitted.context == before)
        {
            self.finish_submission();
        }
    }

    /// 仅在匹配的核心交付后调用；用该共享映像核验声明成员，不能从重绘或保存推断修改已被接受。
    pub fn accept_submission(
        &mut self,
        before: DeclarationContext,
        after: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
    ) -> bool {
        let Some(submitted) = self.submitted.as_ref() else {
            return false;
        };
        let same_author = |a: DeclarationContext, b: DeclarationContext| {
            a.project == b.project
                && a.asset == b.asset
                && a.definition == b.definition
                && a.graph == b.graph
                && a.document_revision == b.document_revision
        };
        if !same_author(submitted.context, before)
            || definition.id != after.definition
            || before.project != after.project
            || before.asset != after.asset
            || before.definition != after.definition
            || before.graph != after.graph
            || after.document_revision != before.document_revision.saturating_add(1)
        {
            return false;
        }
        let request = &submitted.request;
        let expected_name = request.arguments.get(&name("behavior.name"));
        let member = |group: &str, id: &dyn std::fmt::Display| {
            blueprint_editor::behavior::member_ref(
                after.asset.into_raw(),
                after.definition,
                group,
                id,
            )
        };
        let operation = request.operation.as_str();
        let matched = match operation {
            "behavior.function_create" | "behavior.task_create" | "behavior.interface_set" => {
                definition.interfaces.iter().any(|item| {
                    let existing = submitted.definition.interfaces.iter().find(|old| old.id == item.id);
                    let identity = if operation == "behavior.interface_set" {
                        member("interfaces", &item.id) == request.target
                    } else { existing.is_none() };
                    let expected_kind = if operation == "behavior.task_create"
                        || submitted.category == MemberCategory::Task { InterfaceKind::Task }
                        else { InterfaceKind::Function };
                    identity && item.kind == expected_kind
                        && expected_name == Some(&SemanticValue::Text(item.name.clone()))
                        && (if expected_kind == InterfaceKind::Task {
                            !request.arguments.contains_key("behavior.pure") && item.purity == FunctionPurity::Impure
                        } else {
                            request.arguments.get(&name("behavior.pure"))
                                == Some(&SemanticValue::Bool(item.purity == FunctionPurity::Pure))
                        })
                        && request.arguments.get(&name("behavior.visibility"))
                            == Some(&SemanticValue::Text(if item.visibility == InterfaceVisibility::Public { "public" } else { "private" }.into()))
                        && [(&item.inputs, "behavior.inputs"), (&item.outputs, "behavior.outputs")].into_iter().all(|(ports, key)| {
                            let Some(SemanticValue::List(rows)) = request.arguments.get(&name(key)) else { return false; };
                            rows.len() == ports.len() && rows.iter().zip(ports).all(|(row, port)| {
                                let SemanticValue::Object(row) = row else { return false; };
                                row.get(&name("behavior.name")) == Some(&SemanticValue::Text(port.name.clone()))
                                    && row.get(&name("behavior.type")) == Some(&blueprint_editor::public_interface::pin_type_semantic(port.data_type))
                                    && row.get(&name("behavior.port")).is_none_or(|reference| {
                                        if *reference == SemanticValue::Null {
                                            return existing.is_some_and(|old| {
                                                old.inputs.iter().chain(&old.outputs).all(|previous| previous.id != port.id)
                                            });
                                        }
                                        reference == &SemanticValue::Reference(Box::new(blueprint_editor::behavior::declaration_port_ref(
                                            after.asset.into_raw(), after.definition, "interfaces", item.id, port.id)))
                                    })
                            })
                        })
                })
            }
            "behavior.variable_create" | "behavior.variable_set" => definition.variables.iter().any(|item| {
                let identity = if operation == "behavior.variable_set" { member("variables", &item.id) == request.target }
                    else { !submitted.definition.variables.iter().any(|old| old.id == item.id) };
                identity && expected_name == Some(&SemanticValue::Text(item.name.clone()))
                    && request.arguments.get(&name("behavior.type")) == Some(&blueprint_editor::public_interface::pin_type_semantic(item.data_type))
                    && request.arguments.get(&name("behavior.value")) == Some(&blueprint_editor::behavior::author_value_semantic(&item.default))
            }),
            "behavior.interface_delete" => submitted.definition.interfaces.iter().any(|item|
                member("interfaces", &item.id) == request.target && !definition.interfaces.iter().any(|after| after.id == item.id)),
            "behavior.variable_delete" => submitted.definition.variables.iter().any(|item|
                member("variables", &item.id) == request.target && !definition.variables.iter().any(|after| after.id == item.id)),
            "behavior.local_create" | "behavior.local_set" | "behavior.local_delete" => {
                let old = submitted.definition.graphs.iter().find(|graph| Some(graph.id) == before.graph);
                let current = definition.graphs.iter().find(|graph| Some(graph.id) == after.graph);
                match (old, current) {
                    (Some(old), Some(graph)) => {
                        let reference = |id| blueprint_editor::local_authoring::local_ref(after.asset.into_raw(), after.definition, graph.id, id);
                        if operation == "behavior.local_delete" {
                            old.locals.iter().any(|item| reference(item.id) == request.target && !graph.locals.iter().any(|after| after.id == item.id))
                        } else {
                            graph.locals.iter().any(|item| {
                                let identity = if operation == "behavior.local_set" { reference(item.id) == request.target } else { !old.locals.iter().any(|old| old.id == item.id) };
                                identity && expected_name == Some(&SemanticValue::Text(item.name.clone()))
                                    && request.arguments.get(&name("behavior.type")) == Some(&blueprint_editor::public_interface::pin_type_semantic(item.data_type))
                                    && request.arguments.get(&name("behavior.value")).is_none_or(|value| *value == blueprint_editor::behavior::author_value_semantic(&item.default))
                            })
                        }
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if !matched {
            return false;
        }
        self.finish_submission();
        true
    }
    fn finish_submission(&mut self) {
        let Some(submitted) = self.submitted.take() else {
            return;
        };
        // 即使前次提交成功，后续新建的本地草稿仍须保留。
        let unchanged = self.category == submitted.category && self.draft == submitted.draft;
        if unchanged {
            self.dirty = false;
            self.complex = None;
            self.complex_error = None;
        }
    }
    pub fn new_functions_shared(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_functions(context, definition, theme)
    }
    pub fn new_variables_shared(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_variables(context, definition, theme)
    }
    pub fn new_declaration_shared(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_declaration(context, definition, theme)
    }
    /// 只有证明声明草稿完整读取集未变才能续租；当前图正文可变化，表单始终保留最新共享映像。
    pub fn refresh_unchanged_context(
        &mut self,
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
    ) -> Result<bool, String> {
        if self.context.project != context.project
            || self.context.asset != context.asset
            || self.context.definition != context.definition
            || self.context.graph != context.graph
            || definition.id != context.definition
            || context.document_revision < self.context.document_revision
        {
            return Err("声明表单所属资源、图或作者租约已失效".into());
        }
        if Arc::ptr_eq(&self.definition, &definition) {
            self.context = context;
            return Ok(true);
        }
        fn locals(
            definition: &BlueprintDefinition,
            graph: Option<GraphId>,
        ) -> Option<&[LocalVariableDeclaration]> {
            definition
                .graphs
                .iter()
                .find(|g| Some(g.id) == graph)
                .map(|g| g.locals.as_slice())
        }
        let before = &self.definition;
        let purity_sensitive = self.dirty
            && self.category == MemberCategory::Function
            && (self.draft.pure
                || self
                    .choices
                    .iter()
                    .find(|(_, draft)| draft.target == self.draft.target)
                    .is_some_and(|(_, draft)| draft.pure != self.draft.pure));
        if purity_sensitive {
            let bodies_equal = before.graphs.len() == definition.graphs.len()
                && before.graphs.iter().all(|graph| {
                    definition
                        .graphs
                        .iter()
                        .find(|other| other.id == graph.id)
                        .is_some_and(|other| {
                            graph.id == other.id
                                && graph.locals == other.locals
                                && graph.data.nodes == other.data.nodes
                                && graph.data.connections == other.data.connections
                        })
                });
            if !bodies_equal {
                return Err("纯度草稿的函数正文或调用闭包已变化；请取消或重新核对草稿".into());
            }
        }
        let same = before.interfaces == definition.interfaces
            && before.variables == definition.variables
            && before.types == definition.types
            && before.imports == definition.imports
            && before.bindings == definition.bindings
            && before.events == definition.events
            && locals(before, context.graph) == locals(&definition, context.graph);
        if !same {
            if self.dirty {
                return Err("声明读集已变化；保留原草稿，请取消或重新核对后提交".into());
            }
            return Ok(false);
        }
        if context.graph.is_some() && locals(&definition, context.graph).is_none() {
            return Ok(false);
        }
        self.context = context;
        self.definition = definition;
        Ok(true)
    }
    pub fn selected_member(&self) -> AuthorMemberSelection {
        AuthorMemberSelection {
            context: self.context,
            category: self.category,
            target: self.draft.target.clone(),
            graph: self.selected_member_graph(),
        }
    }
    /// 将稳定选择转移到新挂载，不静默转移脏草稿。
    pub fn selection_for_context(
        &self,
        context: DeclarationContext,
    ) -> Result<AuthorMemberSelection, String> {
        if self.context.project != context.project
            || self.context.asset != context.asset
            || self.context.definition != context.definition
            || self.category == MemberCategory::Local && self.context.graph != context.graph
            || self.dirty && self.context != context
        {
            return Err("声明草稿或所属资源已变化，不能自动转移选择".into());
        }
        Ok(AuthorMemberSelection {
            context,
            ..self.selected_member()
        })
    }
    pub fn selected_member_graph(&self) -> Option<GraphTarget> {
        let target = self.draft.target.as_ref()?;
        self.definition
            .interfaces
            .iter()
            .find(|interface| {
                matches!(
                    interface.kind,
                    InterfaceKind::Function | InterfaceKind::Task
                ) && blueprint_editor::behavior::member_ref(
                    self.context.asset.into_raw(),
                    self.definition.id,
                    "interfaces",
                    interface.id,
                ) == *target
            })?
            .graph
            .map(|graph| GraphTarget::Definition {
                definition: self.definition.id,
                graph,
            })
    }
    /// 重排草稿行时原样保留已有 Port/Field 引用。
    pub fn reorder_port(
        &mut self,
        context: DeclarationContext,
        output: bool,
        from: usize,
        to: usize,
    ) -> Result<MemberFormEvent, String> {
        if self.context != context {
            return Err("参数顺序编辑的作者租约已失效".into());
        }
        let rows = if output {
            &mut self.draft.outputs
        } else {
            &mut self.draft.inputs
        };
        if from >= rows.len() || to >= rows.len() {
            return Err("参数顺序目标已失效".into());
        }
        let row = rows.remove(from);
        rows.insert(to, row);
        self.dirty = true;
        Ok(MemberFormEvent::Rebuild)
    }
    pub fn new_functions(
        context: DeclarationContext,
        definition: impl Into<Arc<BlueprintDefinition>>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        let (root, mut form) =
            Self::new_form(context, definition.into(), FormLayout::Functions, theme);
        if let Some(interface) = form.definition.interfaces.iter().find(|interface| {
            interface.graph.is_some()
                && interface.graph == context.graph
                && matches!(
                    interface.kind,
                    InterfaceKind::Function | InterfaceKind::Task
                )
        }) {
            let selection = AuthorMemberSelection {
                context,
                category: if interface.kind == InterfaceKind::Task {
                    MemberCategory::Task
                } else {
                    MemberCategory::Function
                },
                target: Some(blueprint_editor::behavior::member_ref(
                    context.asset.into_raw(),
                    form.definition.id,
                    "interfaces",
                    interface.id,
                )),
                graph: Some(GraphTarget::Definition {
                    definition: form.definition.id,
                    graph: interface.graph.unwrap(),
                }),
            };
            form.select_member(&selection)
                .expect("current graph interface came from this definition");
        }
        (root, form)
    }
    /// 无关画布修改保留已挂载控件；过期草稿不自动换基线。仅声明变化需要原重建/安装路径时返回 true。
    pub fn refresh_author(
        &mut self,
        context: DeclarationContext,
        definition: impl Into<Arc<BlueprintDefinition>>,
    ) -> Result<bool, String> {
        let definition = definition.into();
        if self.context.project != context.project
            || self.context.asset != context.asset
            || self.context.definition != context.definition
            || self.context.graph != context.graph
            || definition.id != context.definition
        {
            return Err("声明资源或图已切换，需要重新挂载表单".into());
        }
        if self.dirty && self.context != context {
            return Err("作者版本已变化；请取消旧草稿后重新编辑".into());
        }
        if Arc::ptr_eq(&self.definition, &definition) {
            self.context = context;
            return Ok(false);
        }
        let locals = |definition: &BlueprintDefinition| {
            definition
                .graphs
                .iter()
                .find(|g| Some(g.id) == context.graph)
                .map(|g| g.locals.clone())
        };
        let changed = self.definition.interfaces != definition.interfaces
            || self.definition.variables != definition.variables
            || self.definition.types != definition.types
            || self.definition.imports != definition.imports
            || locals(&self.definition) != locals(&definition);
        let target = self.draft.target.clone();
        self.context = context;
        self.definition = definition;
        if changed {
            self.refresh_choices();
            self.selected = target
                .and_then(|target| {
                    self.choices
                        .iter()
                        .position(|(_, d)| d.target.as_ref() == Some(&target))
                })
                .map_or(0, |index| index + 1);
            self.draft = if self.selected == 0 {
                Draft::default()
            } else {
                self.choices[self.selected - 1].1.clone()
            };
            self.complex = None;
            self.complex_error = None;
        }
        Ok(changed)
    }
    pub fn member_navigation(&self, action: &UiAction) -> Option<GraphTarget> {
        if self.template.id("member-tree") != Some(action.source)
            || action.kind != UiActionKind::Activated
        {
            return None;
        }
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        else {
            return None;
        };
        crate::hierarchy::member_selection(self.context, &self.definition, key)?.graph
    }
    /// 为按键定位的成员树选择复用完整声明编辑器。
    pub fn new_for_member(
        selection: &AuthorMemberSelection,
        definition: BlueprintDefinition,
        theme: &Theme,
    ) -> Result<(WidgetRef, Self), String> {
        if selection.context.definition != definition.id {
            return Err("声明所属定义已改变".into());
        }
        let (_, mut form) = Self::new_declaration(selection.context, definition, theme);
        form.select_member(selection)?;
        let root = form.rebuild(theme);
        Ok((root, form))
    }
    /// 仅改变表单草稿；调用方在 Rebuild 时按既有路径安装行。
    pub fn select_member(
        &mut self,
        selection: &AuthorMemberSelection,
    ) -> Result<MemberFormEvent, String> {
        if self.context != selection.context
            || !self.categories().contains(&selection.category)
            || selection.category == MemberCategory::Local && self.context.graph.is_none()
        {
            return Err("声明选择的资源、图或作者版本已失效".into());
        }
        let previous_category = self.category;
        self.category = selection.category;
        self.refresh_choices();
        let selected = match &selection.target {
            None => 0,
            Some(target) => match self
                .choices
                .iter()
                .position(|(_, draft)| draft.target.as_ref() == Some(target))
            {
                Some(index) => index + 1,
                None => {
                    self.category = previous_category;
                    self.refresh_choices();
                    return Err("声明引用已失效".into());
                }
            },
        };
        self.selected = selected;
        self.draft = if selected == 0 {
            Draft::default()
        } else {
            self.choices[selected - 1].1.clone()
        };
        self.complex = None;
        self.complex_error = None;
        self.dirty = false;
        Ok(MemberFormEvent::Rebuild)
    }
    pub fn new(
        context: BlueprintEditContext,
        definition: BlueprintDefinition,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_declaration(
            DeclarationContext::from_graph(context, definition.id),
            definition,
            theme,
        )
    }
    pub fn new_declaration(
        context: DeclarationContext,
        definition: impl Into<Arc<BlueprintDefinition>>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_form(context, definition.into(), FormLayout::Declaration, theme)
    }
    pub fn new_variables(
        context: DeclarationContext,
        definition: impl Into<Arc<BlueprintDefinition>>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_form(context, definition.into(), FormLayout::Variables, theme)
    }
    pub(crate) fn new_member_variable(
        selection: &AuthorMemberSelection,
        definition: Arc<BlueprintDefinition>,
        default_only: bool,
        theme: &Theme,
    ) -> Result<(WidgetRef, Self), String> {
        if selection.context.definition != definition.id {
            return Err("声明所属定义已改变".into());
        }
        let (root, mut form) = Self::new_form(
            selection.context,
            definition,
            if default_only {
                FormLayout::MemberDefault
            } else {
                FormLayout::MemberVariable
            },
            theme,
        );
        form.select_member(selection)?;
        if default_only
            && matches!(
                form.draft.ty,
                PinType::Object
                    | PinType::Any
                    | PinType::Resource
                    | PinType::Handle
                    | PinType::Bytes
                    | PinType::Flow
            )
        {
            return Err("此类型的默认值只读".into());
        }
        Ok((root, form))
    }
    /// The object default is read-only here. Never replace an existing binding
    /// with an empty value when displaying or renaming a variable.
    pub(crate) fn member_object_default(&self) -> Option<&str> {
        if self.draft.ty != PinType::Object {
            return None;
        }
        Some(match self.draft.original.as_ref() {
            Some(AuthorValue::Binding(id)) => self
                .definition
                .bindings
                .iter()
                .find(|binding| binding.id == *id)
                .map_or("未解析的绑定", |binding| binding.name.as_str()),
            _ => "None",
        })
    }

    pub(crate) fn new_member_function(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        category: MemberCategory,
        target: Option<ExportId>,
        theme: &Theme,
    ) -> Result<(WidgetRef, Self), String> {
        if definition.id != context.definition {
            return Err("声明所属蓝图已改变".into());
        }
        let (root, mut form) = Self::new_form(
            context,
            definition,
            FormLayout::MemberFunction {
                inline: target.is_none() && category == MemberCategory::Function,
            },
            theme,
        );
        form.select_member(&AuthorMemberSelection {
            context,
            category,
            target: target.map(|id| {
                behavior::member_ref(
                    context.asset.into_raw(),
                    context.definition,
                    "interfaces",
                    id,
                )
            }),
            graph: None,
        })?;
        if target.is_none() {
            form.draft.visibility = InterfaceVisibility::Private;
        }
        Ok((root, form))
    }
    fn new_form(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        layout: FormLayout,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        let mut template = layout.template().with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("members build")
        });
        let root = template.take_root();
        let mut value = Self {
            context,
            definition,
            category: layout.categories()[0],
            draft: Draft::default(),
            dirty: false,
            submitted: None,
            selected: 0,
            template,
            rows: vec![],
            types: vec![],
            choices: vec![],
            layout,
            member_tree: vec![],
            complex: None,
            complex_error: None,
        };
        value.refresh_choices();
        (root, value)
    }
    pub(super) fn categories(&self) -> &'static [MemberCategory] {
        self.layout.categories()
    }
    pub(super) fn default_types(&self) -> Result<crate::slot_inspector::SlotTypes, String> {
        crate::slot_inspector::SlotTypes::from_definition(&self.definition)
    }
    pub(super) fn resolved_default(&self) -> Result<AuthorValue, String> {
        if let Some(complex) = &self.complex {
            return complex.value_candidate();
        }
        if let Some(error) = &self.complex_error {
            return Err(error.clone());
        }
        if let Some(value) = parse_scalar(self.draft.ty, &self.draft.initial)? {
            return Ok(value);
        }
        if let Some(original) = &self.draft.original {
            let old_type = self
                .choices
                .iter()
                .find(|(_, draft)| draft.target == self.draft.target)
                .map(|(_, draft)| draft.ty)
                .unwrap_or(self.draft.ty);
            return convert_default(original, old_type, self.draft.ty)
                .ok_or_else(|| "默认值不能安全转换到所选类型；原值未改变".into());
        }
        if let Some(value) = initial_math_value(&self.definition, self.draft.ty) {
            return Ok(value);
        }
        crate::slot_inspector::default_value(&self.default_types()?, self.draft.ty, 0)
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        let mut values = vec![self.template.output_mut()];
        values.extend(self.rows.iter_mut().map(|(_, _, t)| t.output_mut()));
        if let Some(complex) = &mut self.complex {
            values.push(complex.output_mut());
        }
        values
    }
    pub fn has_draft(&self, scene: &eui::UiScene) -> bool {
        self.dirty
            || self.default_number_pending(scene)
            || self
                .complex
                .as_ref()
                .is_some_and(|complex| complex.has_draft(scene))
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
    /// 输入法组合不属于已分派的语义请求；只退役视图缓冲，保留所有模型及已提交来源。
    pub fn retire_input_composition(&mut self, ui: &mut DeclarativeUi) {
        for id in ["member-name", "member-capacity", "member-initial"]
            .into_iter()
            .filter_map(|key| self.template.id(key))
            .chain(
                self.rows
                    .iter()
                    .filter_map(|(_, _, row)| row.id("row-name")),
            )
        {
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
        if let Some(complex) = self.complex.as_mut() {
            complex.retire_input_composition(ui);
        }
    }
    pub(super) fn cancel_draft_model(&mut self) {
        self.draft = if self.selected == 0 {
            Draft::default()
        } else {
            self.choices[self.selected - 1].1.clone()
        };
        self.dirty = false;
        self.complex = None;
        self.complex_error = None;
    }
    /// 仅取消可丢弃声明缓冲；已发送请求及其匹配的接受/未知结果仍保留精确原草稿。
    pub fn cancel_unconfirmed_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        if self.submitted.is_some() || !self.has_draft(ui.runtime().scene()) {
            return false;
        }
        self.retire_input_composition(ui);
        self.cancel_draft_model();
        // 取消可能恢复不同的输入/输出数量；仅重建表单本地行，不重读作者或重建整个 Workbench。
        for key in ["member-inputs", "member-outputs"] {
            if let Some(id) = self.template.id(key) {
                ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                    let Some(container) = widget.as_any_mut().downcast_mut::<eui::VBox>() else {
                        return;
                    };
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
        if let Some(id) = self.template.id("member-complex-editor") {
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                let Some(container) = widget.as_any_mut().downcast_mut::<eui::OverlayPanel>()
                else {
                    return;
                };
                let old = container
                    .children()
                    .map(|child| child.id())
                    .collect::<Vec<_>>();
                for child in old {
                    container.remove_child(child);
                }
            });
        }
        self.rows.clear();
        self.install_rows(ui);
        self.sync(ui, false, "未确认声明草稿已取消");
        true
    }
}
