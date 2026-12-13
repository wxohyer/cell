//! 展示属性草稿；只有明确确认才排队一次作者操作。
use super::*;

thread_local! {
    static PROPERTIES: ParsedTemplate = ParsedTemplate::parse("blueprint", "organization-properties", 1,
        include_str!("../ui/organization-properties.eui.xml"), "").expect("organization property form");
}

#[derive(Clone, PartialEq)]
enum PropertyObject {
    Comment(CommentBox),
    Group(CollapsedGroup),
    Route(WireRoute),
}
impl PropertyObject {
    fn id(&self) -> PresentationId {
        match self {
            Self::Comment(object) => object.id,
            Self::Group(object) => object.id,
            Self::Route(object) => object.id,
        }
    }
    fn size(&self) -> [f32; 2] {
        match self {
            Self::Comment(object) => object.size,
            Self::Group(object) => object.size,
            Self::Route(_) => [1., 1.],
        }
    }
    fn name(&self) -> &str {
        match self {
            Self::Comment(object) => &object.title,
            Self::Group(object) => &object.title,
            Self::Route(object) => object.name.as_deref().unwrap_or_default(),
        }
    }
    fn is_current(&self, document: &BlueprintEditor) -> bool {
        if let Self::Route(route) = self {
            return document
                .connections
                .iter()
                .find(|edge| {
                    projection::connection_data(document, edge).as_ref() == Some(&route.connection)
                })
                .is_some_and(|edge| match projection::route_for_edge(document, edge) {
                    Some(current) => current == route,
                    None => {
                        route.name.is_none()
                            && route.points.is_empty()
                            && !document.presentation.routes.contains_key(&route.id)
                    }
                });
        }
        Self::current(document, self.id()).as_ref() == Some(self)
    }
    fn current(document: &BlueprintEditor, id: PresentationId) -> Option<Self> {
        document
            .presentation
            .comments
            .get(&id)
            .cloned()
            .map(Self::Comment)
            .or_else(|| {
                document
                    .presentation
                    .groups
                    .get(&id)
                    .cloned()
                    .map(Self::Group)
            })
    }
}

/// 注释/组尺寸和颜色的本地候选，保留对象基线、错误及展示代际。
pub(crate) struct OrganizationPropertiesDraft {
    context: BlueprintEditContext,
    baseline: PropertyObject,
    name: String,
    size: [String; 2],
    rgba: [String; 4],
    error: Option<String>,
    pub(super) generation: u64,
}
impl OrganizationPropertiesDraft {
    fn candidate(&self) -> Result<PropertyObject, String> {
        fn number(text: &str, minimum: f32, maximum: f32) -> Result<f32, String> {
            let value = text
                .trim()
                .parse::<f32>()
                .map_err(|_| "请输入有限数值".to_owned())?;
            if !value.is_finite() || value < minimum || value > maximum {
                return Err(format!("数值必须在 {minimum}–{maximum} 范围内"));
            }
            Ok(value)
        }
        if self.name.len() > blueprint_editor::organization::MAX_ORGANIZATION_TEXT {
            return Err("名称超过长度限制".into());
        }
        if let PropertyObject::Route(route) = &self.baseline {
            let name = self.name.trim();
            if name.is_empty() {
                return Err("请输入连线名称".into());
            }
            let mut route = route.clone();
            route.name = Some(name.into());
            return Ok(PropertyObject::Route(route));
        }
        let size = [
            number(&self.size[0], 1., 10_000_000.)?,
            number(&self.size[1], 1., 10_000_000.)?,
        ];
        match &self.baseline {
            PropertyObject::Comment(comment) => {
                let mut comment = comment.clone();
                comment.title.clone_from(&self.name);
                comment.size = size;
                for (channel, text) in comment.color.iter_mut().zip(&self.rgba) {
                    *channel = number(text, 0., 1.)?;
                }
                Ok(PropertyObject::Comment(comment))
            }
            PropertyObject::Group(group) => {
                let mut group = group.clone();
                group.title.clone_from(&self.name);
                group.size = size;
                Ok(PropertyObject::Group(group))
            }
            PropertyObject::Route(_) => unreachable!(),
        }
    }
    fn operation(candidate: PropertyObject) -> OrganizationOperation {
        match candidate {
            PropertyObject::Comment(comment) => OrganizationOperation::PutComment { comment },
            PropertyObject::Group(group) => OrganizationOperation::Collapse { group },
            PropertyObject::Route(route) => OrganizationOperation::PutRoute { route },
        }
    }
}

/// 属性弹出面板的保留控件及模板，与对应草稿代际绑定。
pub(crate) struct OrganizationPropertiesControls {
    root: eui::WidgetRef,
    template: TemplateInstance,
    pub(super) generation: u64,
}
/// 属性控件动作的目标与代际租约，拒绝旧面板迟到输入。
#[derive(Clone)]
pub(crate) struct OrganizationPropertiesLease {
    context: BlueprintEditContext,
    id: PresentationId,
    generation: u64,
    ids: std::collections::BTreeMap<&'static str, WidgetId>,
}

impl State {
    pub(crate) fn begin_organization_properties(
        &mut self,
        context: BlueprintEditContext,
        id: PresentationId,
    ) -> bool {
        let Some(object) = self
            .author.document
            .as_ref()
            .and_then(|doc| PropertyObject::current(doc, id))
        else {
            return false;
        };
        self.begin_organization_properties_draft(context, object)
    }
    pub(super) fn begin_organization_route_name(
        &mut self,
        context: BlueprintEditContext,
        route: WireRoute,
    ) -> bool {
        self.begin_organization_properties_draft(context, PropertyObject::Route(route))
    }
    fn begin_organization_properties_draft(
        &mut self,
        context: BlueprintEditContext,
        object: PropertyObject,
    ) -> bool {
        if self.author.context != Some(context)
            || self.read_only
            || self.busy
            || self.operation_reason("blueprint.organize").is_some()
            || self.organization_scope_reason(None).is_some()
            || self.org.organization_region_active
            || self.org.organization_properties.is_some()
            || self.org.organization_point_draft
            || self.org.organization_layout.is_some()
            || self.pending.pending_move.is_some()
            || self.pending.pending_field.is_some()
            || self.pending.pending_wire.is_some()
            || !self.edits.is_empty()
            || self
                .author.document
                .as_ref()
                .is_none_or(|doc| !object.is_current(doc))
        {
            return false;
        }
        let size = object.size().map(|value| value.to_string());
        let rgba = match &object {
            PropertyObject::Comment(comment) => comment.color,
            _ => [0.; 4],
        }
        .map(|value| value.to_string());
        self.org.organization_properties_generation =
            self.org.organization_properties_generation.wrapping_add(1);
        self.org.organization_properties = Some(OrganizationPropertiesDraft {
            context,
            name: object.name().to_owned(),
            baseline: object,
            size,
            rgba,
            error: None,
            generation: self.org.organization_properties_generation,
        });
        self.org.organization_properties_lease = None;
        self.epoch = self.epoch.wrapping_add(1);
        true
    }
    pub(crate) fn cancel_organization_properties(&mut self) {
        if self.org.organization_properties.take().is_some() {
            self.epoch = self.epoch.wrapping_add(1);
        }
        self.org.organization_properties_lease = None;
    }
    pub(crate) fn refresh_organization_properties(
        &mut self,
        context: BlueprintEditContext,
        document: &Arc<BlueprintEditor>,
    ) {
        let Some(draft) = &mut self.org.organization_properties else {
            return;
        };
        if !draft.context.same_graph(context) {
            self.cancel_organization_properties();
            return;
        }
        if draft.baseline.is_current(document) {
            draft.context = context;
        } else {
            draft.error = Some("目标已修改或删除；保留草稿，请取消后重新选择".into());
        }
    }
    pub(crate) fn confirm_organization_properties(&mut self) -> Result<bool, String> {
        let Some(mut draft) = self.org.organization_properties.take() else {
            return Ok(false);
        };
        let result = (|| {
            if self.author.context != Some(draft.context) || self.read_only || self.busy {
                return Err("作者租约已变化或当前不可编辑；草稿尚未提交".to_owned());
            }
            let document = self.author.document.as_ref().ok_or("作者图不可用")?;
            if !draft.baseline.is_current(document) {
                return Err("目标已修改或删除；请取消后重新选择".to_owned());
            }
            let candidate = draft.candidate()?;
            if candidate == draft.baseline {
                return Ok(false);
            }
            let operation = OrganizationPropertiesDraft::operation(candidate);
            let graph = document
                .to_graph_data()
                .map_err(|error| format!("{error:?}"))?;
            blueprint_editor::organization::reduce_organization(&graph, &operation)
                .map_err(|error| error.to_string())?;
            if !self.queue_organization(draft.context, operation) {
                return Err("当前有待处理操作；草稿尚未提交".into());
            }
            Ok(true)
        })();
        match result {
            Ok(changed) => {
                self.org.organization_properties_lease = None;
                self.epoch = self.epoch.wrapping_add(1);
                Ok(changed)
            }
            Err(error) => {
                draft.error = Some(error.clone());
                self.org.organization_properties = Some(draft);
                self.epoch = self.epoch.wrapping_add(1);
                Err(error)
            }
        }
    }
}

impl BlueprintViews {
    pub fn begin_organization_properties(
        &self,
        context: BlueprintEditContext,
        id: PresentationId,
    ) -> bool {
        self.state
            .borrow_mut()
            .begin_organization_properties(context, id)
    }
    pub fn confirm_organization_properties(&self) -> Result<bool, String> {
        self.state.borrow_mut().confirm_organization_properties()
    }
    pub fn cancel_organization_properties(&self) {
        self.state.borrow_mut().cancel_organization_properties();
    }
    pub(crate) fn handle_organization_properties_action(&self, action: &UiAction) -> bool {
        let mut state = self.state.borrow_mut();
        let Some(lease) = state.org.organization_properties_lease.clone() else {
            return false;
        };
        let Some((&key, _)) = lease.ids.iter().find(|(_, id)| **id == action.source) else {
            return false;
        };
        if !state.org.organization_properties.as_ref().is_some_and(|draft| {
            draft.generation == lease.generation
                && draft.baseline.id() == lease.id
                && draft.context == lease.context
        }) {
            return false;
        }
        if key == "org-props-cancel" && action.kind == UiActionKind::Activated {
            state.cancel_organization_properties();
            return true;
        }
        if state.author.context != Some(lease.context) || state.read_only || state.busy {
            return true;
        }
        if key == "org-props-apply" && action.kind == UiActionKind::Activated {
            let _ = state.confirm_organization_properties();
            return true;
        }
        if action.kind != UiActionKind::ValueChanged {
            return false;
        }
        let draft = state.org.organization_properties.as_mut().unwrap();
        if let UiActionValue::Text(text) = &action.value {
            if key == "org-props-name" {
                draft.name.clone_from(text);
                draft.error = None;
            } else if text.len() > 64 {
                draft.error = Some("数值输入超过 64 字节预算".into());
            } else if key == "org-props-width" {
                draft.size[0] = text.clone();
                draft.error = None;
            } else if key == "org-props-height" {
                draft.size[1] = text.clone();
                draft.error = None;
            } else if matches!(draft.baseline, PropertyObject::Comment(_))
                && let Some(index) = ["org-props-r", "org-props-g", "org-props-b", "org-props-a"]
                    .iter()
                    .position(|name| *name == key)
            {
                draft.rgba[index] = text.clone();
                draft.error = None;
            }
        } else if key == "org-props-color" && matches!(draft.baseline, PropertyObject::Comment(_)) {
            if let UiActionValue::Color { rgba, .. } = &action.value {
                draft.rgba = rgba.map(|value| (f32::from(value) / 255.).to_string());
                draft.error = None;
            }
        } else {
            return false;
        }
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
}

impl OrganizationPropertiesControls {
    fn new(draft: &OrganizationPropertiesDraft, theme: &eui::Theme) -> Self {
        let mut template = PROPERTIES.with(|form| {
            form.instantiate(&WidgetFactoryRegistry::new(), theme)
                .expect("organization properties")
        });
        let root = template.take_root();
        Self {
            root,
            template,
            generation: draft.generation,
        }
    }
    fn sync(&mut self, state: &State, bounds: Rect) {
        let Some(draft) = &state.org.organization_properties else {
            return;
        };
        let editable = state.author.context == Some(draft.context) && !state.read_only && !state.busy;
        fn visit(
            widget: &mut dyn Widget,
            form: &TemplateInstance,
            draft: &OrganizationPropertiesDraft,
            editable: bool,
        ) {
            let id = widget.id();
            let comment = matches!(draft.baseline, PropertyObject::Comment(_));
            if let Some(visibility) = widget.as_any_mut().downcast_mut::<eui::Visibility>() {
                let show = if form.id("org-props-size") == Some(id) {
                    !matches!(draft.baseline, PropertyObject::Route(_))
                } else {
                    comment
                };
                visibility.set_visibility(if show {
                    eui::WidgetVisibility::Visible
                } else {
                    eui::WidgetVisibility::Collapsed
                });
            }
            if let Some(input) = widget.as_any_mut().downcast_mut::<eui::TextInput>() {
                let keys = [
                    "org-props-width",
                    "org-props-height",
                    "org-props-r",
                    "org-props-g",
                    "org-props-b",
                    "org-props-a",
                ];
                if form.id("org-props-name") == Some(id) {
                    if input.text() != draft.name && input.preedit().is_empty() {
                        input.set_text_silent(&draft.name);
                    }
                    input.set_read_only(!editable);
                } else if let Some(index) = keys.iter().position(|key| form.id(key) == Some(id)) {
                    let value = if index < 2 {
                        &draft.size[index]
                    } else {
                        &draft.rgba[index - 2]
                    };
                    if input.text() != value && input.preedit().is_empty() {
                        input.set_text_silent(value);
                    }
                    input.set_read_only(!editable || index >= 2 && !comment);
                }
            } else if let Some(picker) = widget.as_any_mut().downcast_mut::<eui::ColorPicker>() {
                picker.set_show_alpha(true);
                picker.set_allow_clear(false);
                picker.set_enabled(editable && comment);
                if let Ok(PropertyObject::Comment(candidate)) = draft.candidate() {
                    let color =
                        editor_ui_shared::color_editor::normalized_to_color32(candidate.color);
                    if picker.value() != Some(color) {
                        picker.set_value(Some(color));
                    }
                }
            } else if let Some(button) = widget.as_any_mut().downcast_mut::<eui::Button>() {
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                button.set_enabled(form.id("org-props-cancel") == Some(id) || editable);
            } else if let Some(label) = widget.as_any_mut().downcast_mut::<eui::Label>() {
                if form.id("org-props-title") == Some(id) {
                    label.set_text(match draft.baseline {
                        PropertyObject::Comment(_) => "注释属性",
                        PropertyObject::Group(_) => "区块属性",
                        PropertyObject::Route(_) => "命名连线",
                    });
                }
                if form.id("org-props-error") == Some(id) {
                    label.set_text(
                        draft
                            .error
                            .as_deref()
                            .unwrap_or("仅预览；确认后提交一次作品修改"),
                    );
                }
            }
            widget.visit_children_mut(&mut |child| visit(child, form, draft, editable));
        }
        visit(&mut *self.root, &self.template, draft, editable);
        let width = 340_f32.min(bounds.width().max(0.));
        let height = self.root.preferred_size().y;
        self.root.layout(
            Vec2::new(
                (bounds.max.x - width - 8.).max(bounds.min.x),
                (bounds.min.y + 8.).min((bounds.max.y - height).max(bounds.min.y)),
            ),
            Vec2::new(width, height),
        );
    }
}

impl View {
    pub(crate) fn sync_organization_properties_controls(&mut self) {
        let state = self.state.borrow();
        let Some(draft) = &state.org.organization_properties else {
            self.org.organization_properties_controls = None;
            return;
        };
        if self
            .org.organization_properties_controls
            .as_ref()
            .is_none_or(|controls| controls.generation != draft.generation)
        {
            self.org.organization_properties_controls =
                Some(OrganizationPropertiesControls::new(draft, &self.theme));
        }
        self.org.organization_properties_controls
            .as_mut()
            .unwrap()
            .sync(&state, self.bounds);
    }
    pub(crate) fn publish_organization_properties_controls(&self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let mut state = self.state.borrow_mut();
        state.org.organization_properties_lease = self
            .org.organization_properties_controls
            .as_ref()
            .and_then(|controls| {
                let draft = state.org.organization_properties.as_ref()?;
                if controls.generation != draft.generation {
                    return None;
                }
                Some(OrganizationPropertiesLease {
                    context: draft.context,
                    id: draft.baseline.id(),
                    generation: draft.generation,
                    ids: [
                        "org-props-name",
                        "org-props-width",
                        "org-props-height",
                        "org-props-r",
                        "org-props-g",
                        "org-props-b",
                        "org-props-a",
                        "org-props-color",
                        "org-props-apply",
                        "org-props-cancel",
                    ]
                    .into_iter()
                    .filter_map(|key| controls.template.id(key).map(|id| (key, id)))
                    .collect(),
                })
            });
    }
    pub(crate) fn draw_organization_properties_controls(&self, renderer: &mut Renderer) {
        if let Some(controls) = &self.org.organization_properties_controls {
            renderer.draw_rounded_rect(
                controls.root.bounds(),
                8.,
                Some(self.colors().surface(Color32::from_rgb(29, 38, 47))),
                Some(stroke(
                    self.colors().outline(Color32::from_rgb(104, 136, 151)),
                    1.,
                )),
            );
            renderer.render_widget(&*controls.root);
        }
    }
    pub(crate) fn visit_organization_properties(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(controls) = &self.org.organization_properties_controls {
            visitor(&*controls.root);
        }
    }
    pub(crate) fn visit_organization_properties_mut(
        &mut self,
        visitor: &mut dyn FnMut(&mut dyn Widget),
    ) {
        if let Some(controls) = &mut self.org.organization_properties_controls {
            visitor(&mut *controls.root);
        }
    }
    pub(crate) fn organization_comment_preview(&self, comment: &CommentBox) -> CommentBox {
        let mut preview = self
            .state
            .borrow()
            .org.organization_properties
            .as_ref()
            .filter(|draft| draft.baseline.id() == comment.id)
            .and_then(|draft| draft.candidate().ok())
            .and_then(|object| match object {
                PropertyObject::Comment(comment) => Some(comment),
                _ => None,
            })
            .unwrap_or_else(|| comment.clone());
        if let Some(size) = self.presented_comment_size(comment) {
            preview.size = size;
        }
        preview
    }
    pub(crate) fn organization_group_preview(&self, group: &CollapsedGroup) -> CollapsedGroup {
        self.state
            .borrow()
            .org.organization_properties
            .as_ref()
            .filter(|draft| draft.baseline.id() == group.id)
            .and_then(|draft| draft.candidate().ok())
            .and_then(|object| match object {
                PropertyObject::Group(group) => Some(group),
                _ => None,
            })
            .unwrap_or_else(|| group.clone())
    }
    pub(crate) fn organization_group_size_preview(
        &self,
    ) -> std::collections::BTreeMap<PresentationId, [f32; 2]> {
        self.state
            .borrow()
            .org.organization_properties
            .as_ref()
            .and_then(|draft| draft.candidate().ok())
            .and_then(|candidate| match candidate {
                PropertyObject::Group(group) => Some((group.id, group.size)),
                _ => None,
            })
            .into_iter()
            .collect()
    }
}
