//! 类型化 Slot 草稿编辑器；嵌套路径来自已验证元数据，不接受裸 ID。
use crate::form_projection as projection;
use blueprint_editor::{
    AuthorValue, BlueprintDefinition, FieldId, ImportId, LibraryImport, LibraryImportId, PinType,
    PublicInterfaceSignature, TypeDeclaration, TypeDeclarationKind, VariantId,
};
use cell_semantics::{SemanticName, SemanticRef, SemanticValue};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    Button, DeclarativeUi, SelectOption, TextInput, Theme, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId, WidgetRef,
};
use std::collections::BTreeMap;
thread_local! {static FORM:ParsedTemplate=ParsedTemplate::parse("blueprint","slot-inspector",1,include_str!("../ui/slot-inspector.eui.xml"),"").expect("slot template");}
/// 嵌套值编辑可用的已验证本地、导入与库类型目录，不表示实现已安装。
#[derive(Clone, Default)]
pub struct SlotTypes {
    pub local: Vec<TypeDeclaration>,
    pub imported: BTreeMap<ImportId, Vec<TypeDeclaration>>,
    /// 完整只读描述符；存在描述符不表示实现已安装。
    pub libraries: Vec<LibraryImport>,
    /// 公开转发同时保留外层导入及真实库导入身份。
    pub imported_libraries: BTreeMap<ImportId, Vec<LibraryImport>>,
    pub bindings: Vec<(String, blueprint_editor::BindingId, bool)>,
}
impl SlotTypes {
    pub fn from_definition(definition: &BlueprintDefinition) -> Result<Self, String> {
        definition
            .validate(Default::default())
            .map_err(|e| e.to_string())?;
        let mut value = Self {
            local: definition.types.clone(),
            libraries: definition.library_imports.clone(),
            ..Default::default()
        };
        for import in &definition.imports {
            let mut declarations = Vec::new();
            for declaration in import.signature.required_types.iter().chain(
                import
                    .signature
                    .required_import_types
                    .iter()
                    .flat_map(|contract| &contract.types),
            ) {
                // ImportedType 没有内层来源选择器；保留明确拒绝歧义的行为，不把两个来源展平。
                import
                    .signature
                    .unique_definition_type_address(declaration.id)
                    .map_err(|e| e.to_string())?;
                declarations.push(declaration.clone());
            }
            value.imported.insert(import.id, declarations);
            value
                .imported_libraries
                .insert(import.id, import.signature.required_library_types.clone());
        }
        Ok(value)
    }
    /// 用于尚未创建外层公开导入时的真实只读导出签名。
    pub fn from_public_signature(signature: &PublicInterfaceSignature) -> Result<Self, String> {
        signature.validate().map_err(|e| e.to_string())?;
        let mut imported: BTreeMap<ImportId, Vec<TypeDeclaration>> = BTreeMap::new();
        for contract in &signature.required_import_types {
            // 校验已拒绝不同来源间的 TypeId 歧义；转发可合法地为不相交 Definition 闭包复用同一外层导入，完整签名仍保留各来源。
            imported
                .entry(contract.import)
                .or_default()
                .extend(contract.types.iter().cloned());
        }
        let mut imported_libraries: BTreeMap<ImportId, Vec<LibraryImport>> = BTreeMap::new();
        for port in signature.inputs.iter().chain(&signature.outputs) {
            if let PinType::ImportedLibraryType {
                import, library, ..
            } = port.data_type
            {
                let descriptor = signature
                    .required_library_types
                    .iter()
                    .find(|descriptor| descriptor.id == library)
                    .ok_or("公开端口缺少完整库类型合同")?;
                let descriptors = imported_libraries.entry(import).or_default();
                if !descriptors.iter().any(|existing| existing.id == library) {
                    // 只有真实端口才能授权此导出方内部地址；为嵌套/默认声明保留完整合同。
                    descriptors.push(descriptor.clone());
                }
            }
        }
        Ok(Self {
            local: signature.required_types.clone(),
            imported,
            libraries: signature.required_library_types.clone(),
            imported_libraries,
            ..Default::default()
        })
    }
}
#[derive(Clone)]
pub enum SlotEditorKind {
    Value {
        ty: PinType,
        value: AuthorValue,
        types: SlotTypes,
    },
    Resource(Vec<(String, SemanticValue)>),
    Local(Vec<(String, SemanticRef)>),
}
/// 单个 Slot 值编辑目标的语义引用、标签与编辑器描述。
#[derive(Clone)]
pub struct SlotEntry {
    pub target: SemanticRef,
    pub label: String,
    pub editor: SlotEditorKind,
}
#[derive(Clone)]
enum PathPart {
    Index(usize),
    Field(FieldId),
}
/// 嵌套作者值中容器和叶子的类型化路径及显示标签。
#[derive(Clone)]
struct ValuePath {
    parts: Vec<PathPart>,
    label: String,
}
impl ValuePath {
    fn root(value: &AuthorValue, types: &SlotTypes) -> Result<Vec<Self>, String> {
        Self {
            parts: Vec::new(),
            label: "值".into(),
        }
        .collect(value, types, 0)
    }

    fn child(&self, part: PathPart, label: String) -> Self {
        let mut parts = self.parts.clone();
        parts.push(part);
        Self { parts, label }
    }

    fn collect(
        self,
        value: &AuthorValue,
        types: &SlotTypes,
        existing: usize,
    ) -> Result<Vec<Self>, String> {
        const LIMIT: usize = 4096;
        let mut work = vec![(self, value)];
        let mut paths = Vec::new();
        while let Some((path, value)) = work.pop() {
            let children = match value {
                AuthorValue::Array { items, .. } => items.len(),
                AuthorValue::Struct { fields, .. } => fields.len(),
                _ => 0,
            };
            // Include pending siblings before materializing labels and path segments.
            if existing + paths.len() + work.len() + 1 + children > LIMIT {
                return Err("值路径超出 4096 项预算".into());
            }
            match value {
                AuthorValue::Array { items, .. } => {
                    for (index, value) in items.iter().enumerate().rev() {
                        let child =
                            path.child(PathPart::Index(index), format!("{}[{index}]", path.label));
                        work.push((child, value));
                    }
                }
                AuthorValue::Struct { ty, fields } => {
                    let declared = declaration(types, *ty).and_then(|(d, _)| match &d.body {
                        TypeDeclarationKind::Struct { fields } => Some(fields),
                        _ => None,
                    });
                    for (id, value) in fields.iter().rev() {
                        let name = declared
                            .and_then(|fields| fields.iter().find(|field| field.id == *id))
                            .map_or("字段", |field| field.name.as_str());
                        let child =
                            path.child(PathPart::Field(*id), format!("{}.{name}", path.label));
                        work.push((child, value));
                    }
                }
                _ => {}
            }
            paths.push(path);
        }
        Ok(paths)
    }
}

/// Slot 表单确认产生的语义目标、操作及参数，由外层适配正式命令。
#[derive(Clone)]
pub struct SlotRequest {
    pub target: SemanticRef,
    pub operation: SemanticName,
    pub arguments: BTreeMap<SemanticName, SemanticValue>,
}
// Bind each template generation once. Delayed actions must match the current controls.
struct SlotControls {
    heading: WidgetId,
    entry: WidgetId,
    path: WidgetId,
    choice: WidgetId,
    value: WidgetId,
    apply: WidgetId,
    reset: WidgetId,
    cancel: WidgetId,
    add: WidgetId,
    remove: WidgetId,
    status: WidgetId,
}

impl SlotControls {
    fn instantiate(theme: &Theme) -> Result<(TemplateInstance, Self), String> {
        let template = FORM
            .with(|p| p.instantiate(&eui::WidgetFactoryRegistry::new(), theme))
            .map_err(|e| e.to_string())?;
        let id = |key: &str| {
            template
                .id(key)
                .ok_or_else(|| format!("实例参数模板缺少控件 {key}"))
        };
        let controls = Self {
            heading: id("slot-heading")?,
            entry: id("slot-entry")?,
            path: id("slot-path")?,
            choice: id("slot-choice")?,
            value: id("slot-value")?,
            apply: id("slot-apply")?,
            reset: id("slot-reset")?,
            cancel: id("slot-cancel")?,
            add: id("slot-add")?,
            remove: id("slot-remove")?,
            status: id("slot-status")?,
        };
        Ok((template, controls))
    }
}

/// 有界嵌套值保留式表单，持有本地候选、路径和校验反馈，确认前不写作者。
pub struct SlotInspector {
    template: TemplateInstance,
    controls: SlotControls,
    entries: Vec<SlotEntry>,
    selected: usize,
    draft: Option<AuthorValue>,
    paths: Vec<ValuePath>,
    path: usize,
    choice: Option<usize>,
    input: String,
    error: Option<String>,
    dirty: bool,
    rebuild: bool,
    staging: bool,
    baseline_choices: Vec<Option<usize>>,
    original_values: Vec<Option<AuthorValue>>,
    declaration_mode: bool,
}
fn name(s: &str) -> Result<SemanticName, String> {
    s.parse().map_err(|_| format!("无效的实例参数语义名 {s}"))
}
#[derive(Clone, Copy)]
enum TypeContext {
    Local,
    DefinitionImport(ImportId),
    Library(LibraryImportId),
    ImportedLibrary {
        import: ImportId,
        library: LibraryImportId,
    },
}
fn unique<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let value = values.next()?;
    values.next().is_none().then_some(value)
}
fn declaration(types: &SlotTypes, ty: PinType) -> Option<(&TypeDeclaration, TypeContext)> {
    match ty {
        PinType::NamedType(id) => {
            unique(types.local.iter().filter(|t| t.id == id)).map(|d| (d, TypeContext::Local))
        }
        PinType::ImportedType { import, type_id } => unique(
            types
                .imported
                .get(&import)?
                .iter()
                .filter(|t| t.id == type_id),
        )
        .map(|d| (d, TypeContext::DefinitionImport(import))),
        PinType::LibraryType { import, type_id } => {
            let library = unique(
                types
                    .libraries
                    .iter()
                    .filter(|library| library.id == import),
            )?;
            unique(library.library.types.iter().filter(|t| t.id == type_id))
                .map(|d| (d, TypeContext::Library(import)))
        }
        PinType::ImportedLibraryType {
            import,
            library,
            type_id,
        } => {
            let descriptor = unique(
                types
                    .imported_libraries
                    .get(&import)?
                    .iter()
                    .filter(|descriptor| descriptor.id == library),
            )?;
            unique(descriptor.library.types.iter().filter(|t| t.id == type_id))
                .map(|d| (d, TypeContext::ImportedLibrary { import, library }))
        }
        _ => None,
    }
}
fn qualify(ty: PinType, context: TypeContext) -> PinType {
    match (ty, context) {
        (PinType::NamedType(type_id), TypeContext::DefinitionImport(import)) => {
            PinType::ImportedType { import, type_id }
        }
        (PinType::NamedType(type_id), TypeContext::Library(import)) => {
            PinType::LibraryType { import, type_id }
        }
        (PinType::NamedType(type_id), TypeContext::ImportedLibrary { import, library }) => {
            PinType::ImportedLibraryType {
                import,
                library,
                type_id,
            }
        }
        _ => ty,
    }
}
pub fn default_value(types: &SlotTypes, ty: PinType, depth: usize) -> Result<AuthorValue, String> {
    default_value_bounded(types, ty, depth, &mut 0, None)
}
fn default_value_bounded(
    types: &SlotTypes,
    ty: PinType,
    depth: usize,
    budget: &mut usize,
    numeric: Option<&blueprint_editor::NumericContract>,
) -> Result<AuthorValue, String> {
    *budget = budget.saturating_add(1);
    if *budget > 16384 {
        return Err("默认值超过 16384 节点预算".into());
    }
    if depth > 32 {
        return Err("类型深度超出预算".into());
    }
    if let Some(numeric) = numeric {
        numeric.validate_for(ty).map_err(|e| e.to_string())?;
        return match numeric
            .suggested_value()
            .map_err(|_| "此范围没有合法的数值默认值")?
        {
            blueprint_editor::function_library_contract::ScalarValue::Integer(v) => {
                Ok(AuthorValue::Integer(v))
            }
            blueprint_editor::function_library_contract::ScalarValue::Number(v) => {
                Ok(AuthorValue::Number(v))
            }
            _ => Err("数值成员合同不匹配".into()),
        };
    }
    Ok(match ty {
        PinType::Bytes => return Err("字节值仅在运行时产生，不能声明持久默认值".into()),
        PinType::Boolean => AuthorValue::Boolean(false),
        PinType::Integer => AuthorValue::Integer(0),
        PinType::Number => AuthorValue::Number(0.),
        PinType::String => AuthorValue::String(String::new()),
        PinType::Text => AuthorValue::Text(String::new()),
        PinType::Name => AuthorValue::Name(String::new()),
        PinType::Color => AuthorValue::Color([0.; 4]),
        PinType::Vector => AuthorValue::Vector([0.; 3]),
        PinType::Any | PinType::Object | PinType::Handle | PinType::Resource => AuthorValue::None,
        PinType::NamedType(_)
        | PinType::ImportedType { .. }
        | PinType::LibraryType { .. }
        | PinType::ImportedLibraryType { .. } => {
            let (decl, import) = declaration(types, ty).ok_or("类型表未完整读取")?;
            match &decl.body {
                TypeDeclarationKind::Array { .. } => AuthorValue::Array { ty, items: vec![] },
                TypeDeclarationKind::Struct { fields } => AuthorValue::Struct {
                    ty,
                    fields: fields
                        .iter()
                        .map(|f| {
                            Ok((
                                f.id,
                                default_value_bounded(
                                    types,
                                    qualify(f.data_type, import),
                                    depth + 1,
                                    budget,
                                    f.numeric.as_ref(),
                                )?,
                            ))
                        })
                        .collect::<Result<_, String>>()?,
                },
                TypeDeclarationKind::Enum { variants } => AuthorValue::Enum {
                    ty,
                    variant: variants.first().ok_or("枚举没有成员")?.id,
                },
            }
        }
        PinType::Flow => return Err("执行流不能作为参数值".into()),
    })
}
fn at<'a>(mut value: &'a AuthorValue, path: &[PathPart]) -> Option<&'a AuthorValue> {
    for part in path {
        value = match (part, value) {
            (PathPart::Index(i), AuthorValue::Array { items, .. }) => items.get(*i)?,
            (PathPart::Field(id), AuthorValue::Struct { fields, .. }) => fields.get(id)?,
            _ => return None,
        };
    }
    Some(value)
}
fn at_mut<'a>(mut value: &'a mut AuthorValue, path: &[PathPart]) -> Option<&'a mut AuthorValue> {
    for part in path {
        value = match (part, value) {
            (PathPart::Index(i), AuthorValue::Array { items, .. }) => items.get_mut(*i)?,
            (PathPart::Field(id), AuthorValue::Struct { fields, .. }) => fields.get_mut(id)?,
            _ => return None,
        };
    }
    Some(value)
}
fn scalar_text(value: &AuthorValue) -> Option<String> {
    Some(match value {
        AuthorValue::Boolean(v) => v.to_string(),
        AuthorValue::Integer(v) => v.to_string(),
        AuthorValue::Number(v) => v.to_string(),
        AuthorValue::String(v) | AuthorValue::Text(v) | AuthorValue::Name(v) => v.clone(),
        AuthorValue::Color(v) => v
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        AuthorValue::Vector(v) => v
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        _ => return None,
    })
}
fn components<T: std::str::FromStr + Copy + Default, const N: usize>(
    text: &str,
    finite: fn(T) -> bool,
    error: &str,
) -> Result<[T; N], String> {
    let mut parts = text.split(',');
    let mut result = [T::default(); N];
    for component in &mut result {
        *component = parts
            .next()
            .and_then(|part| part.trim().parse().ok())
            .filter(|value| finite(*value))
            .ok_or(error)?;
    }
    if parts.next().is_some() {
        return Err(error.into());
    }
    Ok(result)
}

fn parse_scalar(old: &AuthorValue, text: &str) -> Result<AuthorValue, String> {
    Ok(match old {
        AuthorValue::Boolean(_) => {
            AuthorValue::Boolean(text.parse().map_err(|_| "布尔值必须为 true 或 false")?)
        }
        AuthorValue::Integer(_) => AuthorValue::Integer(text.parse().map_err(|_| "请输入整数")?),
        AuthorValue::Number(_) => {
            let n: f64 = text.parse().map_err(|_| "请输入数值")?;
            if !n.is_finite() {
                return Err("数值必须有限".into());
            }
            AuthorValue::Number(n)
        }
        AuthorValue::String(_) => AuthorValue::String(text.into()),
        AuthorValue::Text(_) => AuthorValue::Text(text.into()),
        AuthorValue::Name(_) => AuthorValue::Name(text.into()),
        AuthorValue::Color(_) => {
            AuthorValue::Color(components(text, f32::is_finite, "颜色需要四个有限数值")?)
        }
        AuthorValue::Vector(_) => {
            AuthorValue::Vector(components(text, f64::is_finite, "向量需要三个有限数值")?)
        }
        _ => return Err("请使用受约束的类型或对象选择".into()),
    })
}
impl SlotInspector {
    pub fn new(entries: Vec<SlotEntry>, theme: &Theme) -> Result<(WidgetRef, Self), String> {
        if entries.len() > 1024 {
            return Err("参数数量超出 1024 项预算".into());
        }
        let (mut template, controls) = SlotControls::instantiate(theme)?;
        let root = template.take_root();
        let baseline_choices = vec![None; entries.len()];
        let original_values = entries
            .iter()
            .map(|entry| match &entry.editor {
                SlotEditorKind::Value { value, .. } => Some(value.clone()),
                _ => None,
            })
            .collect();
        let mut value = Self {
            template,
            controls,
            entries,
            selected: 0,
            draft: None,
            paths: vec![],
            path: 0,
            choice: None,
            input: String::new(),
            error: None,
            dirty: false,
            rebuild: false,
            staging: false,
            baseline_choices,
            original_values,
            declaration_mode: false,
        };
        value.select(0)?;
        value.rebuild = false;
        Ok((root, value))
    }
    pub fn take_rebuild(&mut self, theme: &Theme) -> Option<WidgetRef> {
        if !self.rebuild {
            return None;
        }
        Some(self.rebuild_view(theme))
    }
    pub fn rebuild_view(&mut self, theme: &Theme) -> WidgetRef {
        (self.template, self.controls) =
            SlotControls::instantiate(theme).expect("validated slot template");
        self.rebuild = false;
        self.template.take_root()
    }
    pub fn needs_rebuild(&self) -> bool {
        self.rebuild
    }
    pub fn set_declaration_mode(&mut self) {
        self.declaration_mode = true;
        self.staging = true;
    }
    pub fn value_candidate(&self) -> Result<AuthorValue, String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if !matches!(
            self.entries.get(self.selected).map(|entry| &entry.editor),
            Some(SlotEditorKind::Value { .. })
        ) {
            return Err("当前声明默认值已失效".into());
        }
        self.draft
            .clone()
            .ok_or_else(|| "当前声明默认值已失效".into())
    }
    pub fn accept_staged_candidate(&mut self) {
        if let (
            Some(SlotEntry {
                editor: SlotEditorKind::Value { value, .. },
                ..
            }),
            Some(draft),
        ) = (self.entries.get_mut(self.selected), self.draft.as_ref())
        {
            *value = draft.clone();
        }
        if let Some(choice) = self.baseline_choices.get_mut(self.selected) {
            *choice = self.choice;
        }
        self.dirty = false;
    }
    pub fn set_staging(&mut self, staging: bool) {
        self.staging = staging;
    }
    pub fn output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
    pub fn has_draft(&self, scene: &eui::UiScene) -> bool {
        self.dirty || self.has_composition(scene)
    }
    /// 仅结束本地输入法/编辑资格；外层 Host 仍可能持有已提交或未知请求的精确来源与模型。
    pub fn retire_input_composition(&mut self, ui: &mut DeclarativeUi) {
        ui.runtime_mut()
            .scene_mut()
            .retire_widget_edit_session(self.controls.value, true);
    }
    fn select(&mut self, index: usize) -> Result<(), String> {
        // Resolve the entire candidate before retiring the previous input session.
        let (draft, paths) = match self.entries.get(index).map(|e| &e.editor) {
            Some(SlotEditorKind::Value { value, types, .. }) => {
                let paths = ValuePath::root(value, types)?;
                (Some(value.clone()), paths)
            }
            _ => (None, Vec::new()),
        };
        self.selected = index;
        self.draft = draft;
        self.paths = paths;
        self.path = 0;
        self.dirty = false;
        self.rebuild = true;
        self.refresh_input();
        if self.draft.is_none() {
            self.choice = self.baseline_choices.get(index).copied().flatten();
        }
        Ok(())
    }
    fn current_mut(&mut self) -> Result<&mut AuthorValue, String> {
        let path = self.paths.get(self.path).ok_or("值路径已退休")?;
        at_mut(self.draft.as_mut().ok_or("值已退休")?, &path.parts)
            .ok_or_else(|| "值路径已退休".into())
    }
    fn current(&self) -> Option<&AuthorValue> {
        at(self.draft.as_ref()?, &self.paths.get(self.path)?.parts)
    }
    fn refresh_input(&mut self) {
        self.choice = None;
        self.input = match (self.current(), self.current_numeric()) {
            (Some(AuthorValue::Number(value)), Some(numeric))
                if numeric.value_type
                    == blueprint_editor::function_library_contract::ScalarType::Number32 =>
            {
                (*value as f32).to_string()
            }
            (value, _) => value.and_then(scalar_text).unwrap_or_default(),
        };
        self.error = None;
    }
    fn current_type(&self) -> Option<PinType> {
        self.current_contract().map(|(ty, _)| ty)
    }
    fn current_numeric(&self) -> Option<&blueprint_editor::NumericContract> {
        self.current_contract()?.1
    }
    // Resolve each segment in its declaring import. Presentation and choices must
    // agree on both the qualified field type and its numeric width.
    fn current_contract(&self) -> Option<(PinType, Option<&blueprint_editor::NumericContract>)> {
        let SlotEditorKind::Value { ty, types, .. } = &self.entries.get(self.selected)?.editor
        else {
            return None;
        };
        let mut ty = *ty;
        let mut numeric = None;
        for part in &self.paths.get(self.path)?.parts {
            let (declaration, context) = declaration(types, ty)?;
            match (part, &declaration.body) {
                (
                    PathPart::Index(_),
                    TypeDeclarationKind::Array {
                        element,
                        element_numeric,
                        ..
                    },
                ) => {
                    ty = qualify(*element, context);
                    numeric = element_numeric.as_ref();
                }
                (PathPart::Field(id), TypeDeclarationKind::Struct { fields }) => {
                    let field = fields.iter().find(|field| field.id == *id)?;
                    ty = qualify(field.data_type, context);
                    numeric = field.numeric.as_ref();
                }
                _ => return None,
            }
        }
        Some((ty, numeric))
    }
    fn choices(&self) -> Vec<(String, SemanticValue)> {
        if let Some(ty @ (PinType::Handle | PinType::Resource)) = self.current_type() {
            let SlotEditorKind::Value { types, .. } = &self.entries[self.selected].editor else {
                unreachable!()
            };
            return std::iter::once(("未绑定".into(), SemanticValue::Null))
                .chain(
                    types
                        .bindings
                        .iter()
                        .filter(|(_, _, resource)| *resource == (ty == PinType::Resource))
                        .map(|(label, id, _)| (label.clone(), SemanticValue::Text(id.to_string()))),
                )
                .collect();
        }

        match self.entries.get(self.selected).map(|e| &e.editor) {
            Some(SlotEditorKind::Resource(values)) => values.clone(),
            Some(SlotEditorKind::Local(values)) => values
                .iter()
                .map(|(s, r)| (s.clone(), SemanticValue::Reference(Box::new(r.clone()))))
                .collect(),
            Some(SlotEditorKind::Value { types, .. }) => match self.current() {
                Some(AuthorValue::Enum { ty, .. }) => declaration(types, *ty)
                    .and_then(|(d, _)| match &d.body {
                        TypeDeclarationKind::Enum { variants } => Some(
                            variants
                                .iter()
                                .map(|v| (v.name.clone(), SemanticValue::Text(v.id.to_string())))
                                .collect(),
                        ),
                        _ => None,
                    })
                    .unwrap_or_default(),
                _ => vec![],
            },
            _ => vec![],
        }
    }
    pub fn sync(&self, ui: &mut DeclarativeUi, enabled: bool, status: &str) {
        let ids = &self.controls;
        let choices = self.choices();
        let selected = self.choice.or_else(|| {
            if let Some(AuthorValue::Enum { variant, .. }) = self.current() {
                choices
                    .iter()
                    .position(|(_, v)| *v == SemanticValue::Text(variant.to_string()))
            } else {
                None
            }
        });
        let scene = ui.runtime_mut().scene_mut();
        if self.declaration_mode {
            projection::label(scene, ids.heading, "声明默认值");
            for (id, label) in [
                (ids.apply, "暂存默认值"),
                (ids.reset, "恢复声明值"),
                (ids.cancel, "取消默认值修改"),
            ] {
                projection::update::<Button>(
                    scene,
                    id,
                    |w| w.label() != label,
                    |w| w.set_label(label),
                );
            }
        }
        for (id, options, index) in [
            (
                ids.entry,
                self.entries
                    .iter()
                    .map(|e| e.label.clone())
                    .collect::<Vec<_>>(),
                (!self.entries.is_empty()).then_some(self.selected),
            ),
            (
                ids.path,
                self.paths.iter().map(|p| p.label.clone()).collect(),
                (!self.paths.is_empty()).then_some(self.path),
            ),
            (
                ids.choice,
                choices.iter().map(|(s, _)| s.clone()).collect(),
                selected,
            ),
        ] {
            let options: Vec<_> = options
                .into_iter()
                .enumerate()
                .map(|(i, s)| SelectOption::new(i.to_string(), s))
                .collect();
            let enabled =
                enabled && !options.is_empty() && !(self.declaration_mode && id == ids.entry);
            projection::select(scene, id, options, index, enabled);
        }
        projection::input(
            scene,
            ids.value,
            &self.input,
            !enabled || self.current().and_then(scalar_text).is_none(),
        );
        let array = enabled && matches!(self.current(), Some(AuthorValue::Array { .. }));
        for (id, allowed) in [
            (ids.apply, enabled && self.error.is_none()),
            (ids.reset, enabled && self.draft.is_some()),
            (ids.cancel, true),
            (ids.add, array),
            (ids.remove, array),
        ] {
            projection::button(scene, id, !self.entries.is_empty() && allowed);
        }
        projection::label(scene, ids.status, self.error.as_deref().unwrap_or(status));
    }
    fn edit_array(&mut self, add: bool) -> Result<(), String> {
        let Some(SlotEditorKind::Value { types, .. }) =
            self.entries.get(self.selected).map(|e| &e.editor)
        else {
            return Err("参数类型已退休".into());
        };
        let AuthorValue::Array { ty, items } = self.current().ok_or("数组已退休")? else {
            return Err("当前路径不是数组".into());
        };
        let (decl, import) = declaration(types, *ty).ok_or("数组类型未完整读取")?;
        let TypeDeclarationKind::Array {
            element,
            max_items,
            ref element_numeric,
        } = decl.body
        else {
            return Err("数组声明不匹配".into());
        };
        if add && items.len() >= max_items as usize {
            return Err("数组已达到声明容量".into());
        }
        // Paths are in preorder. Only the final element's contiguous subtree
        // changes, so no previous value, sibling path or large string is cloned.
        let parent = self.paths.get(self.path).ok_or("数组路径已退休")?;
        let depth = parent.parts.len();
        let end = self.path
            + 1
            + self.paths[self.path + 1..]
                .iter()
                .take_while(|p| p.parts.len() > depth)
                .count();
        if add {
            let value = default_value_bounded(
                types,
                qualify(element, import),
                0,
                &mut 0,
                element_numeric.as_ref(),
            )?;
            let branch = parent.child(
                PathPart::Index(items.len()),
                format!("{}[{}]", parent.label, items.len()),
            );
            let paths = branch.collect(&value, types, self.paths.len())?;
            let AuthorValue::Array { items, .. } = self.current_mut()? else {
                return Err("数组已退休".into());
            };
            items.push(value);
            self.paths.splice(end..end, paths);
        } else {
            if items.is_empty() {
                return Ok(());
            }
            let last = self.paths[self.path + 1..end]
                .iter()
                .rposition(|p| p.parts.len() == depth + 1)
                .ok_or("数组路径已退休")?
                + self.path
                + 1;
            let AuthorValue::Array { items, .. } = self.current_mut()? else {
                return Err("数组已退休".into());
            };
            items.pop();
            self.paths.drain(last..end);
        }
        self.dirty = true;
        self.rebuild = true;
        self.refresh_input();
        Ok(())
    }

    pub fn is_navigation(&self, action: &UiAction) -> bool {
        action.kind == UiActionKind::SelectionChanged
            && [self.controls.entry, self.controls.path].contains(&action.source)
            || action.kind == UiActionKind::Activated && action.source == self.controls.cancel
    }
    pub fn action(&mut self, action: &UiAction) -> Result<Option<Option<SlotRequest>>, String> {
        let selected = match &action.value {
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } if action.kind == UiActionKind::SelectionChanged => key.parse::<usize>().ok(),
            _ => None,
        };
        if let Some(index) = selected {
            if action.source == self.controls.entry {
                if self.declaration_mode {
                    return Ok(None);
                }
                if index >= self.entries.len() {
                    return Err("参数已退休".into());
                }
                self.select(index)?;
                return Ok(Some(None));
            }
            if action.source == self.controls.path {
                if index >= self.paths.len() {
                    return Err("值路径已退休".into());
                }
                self.path = index;
                self.rebuild = true;
                self.refresh_input();
                return Ok(Some(None));
            }
            if action.source == self.controls.choice {
                let choices = self.choices();
                let (_, choice) = choices.get(index).ok_or("参数选项已退休")?;
                if let Some(AuthorValue::Enum { ty, .. }) = self.current() {
                    let SemanticValue::Text(id) = choice else {
                        return Err("枚举选项错误".into());
                    };
                    let variant: VariantId = id.parse().map_err(|_| "枚举选项失效")?;
                    let new = AuthorValue::Enum { ty: *ty, variant };
                    *self.current_mut()? = new;
                }
                if matches!(
                    self.current_type(),
                    Some(PinType::Handle | PinType::Resource)
                ) {
                    let value = match choice {
                        SemanticValue::Null => AuthorValue::None,
                        SemanticValue::Text(id) => {
                            AuthorValue::Binding(id.parse().map_err(|_| "绑定选项已退休")?)
                        }
                        _ => return Err("绑定选项错误".into()),
                    };
                    *self.current_mut()? = value;
                }
                self.choice = Some(index);
                self.dirty = true;
                return Ok(Some(None));
            }
        }
        if action.source == self.controls.value
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Text(text) = &action.value
        {
            if text.len() > 16384 {
                return Err("字段文本超出预算".into());
            }
            let result = parse_scalar(self.current().ok_or("值已退休")?, text);
            self.input = text.clone();
            self.dirty = true;
            match result {
                Ok(value) => {
                    let bytes = self
                        .draft
                        .as_ref()
                        .map_or(0, AuthorValue::text_bytes)
                        .saturating_sub(self.current().map_or(0, AuthorValue::text_bytes))
                        .saturating_add(value.text_bytes());
                    if bytes > 2 * 1024 * 1024 {
                        self.error = Some("实例值文本超过 2 MiB 预算".into());
                        return Ok(Some(None));
                    }
                    *self.current_mut()? = value;
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
            return Ok(Some(None));
        }
        if action.kind != UiActionKind::Activated {
            return Ok(None);
        }
        if action.source == self.controls.cancel {
            self.select(self.selected)?;
            return Ok(Some(None));
        }
        let add = action.source == self.controls.add;
        if add || action.source == self.controls.remove {
            self.edit_array(add)?;
            return Ok(Some(None));
        }
        if action.source == self.controls.apply || action.source == self.controls.reset {
            if let Some(error) = &self.error {
                return Err(error.clone());
            }
            let reset = action.source == self.controls.reset;
            if reset && self.staging {
                let original = self
                    .original_values
                    .get(self.selected)
                    .and_then(Option::as_ref);
                self.paths = match (original, self.entries.get(self.selected).map(|e| &e.editor)) {
                    (Some(value), Some(SlotEditorKind::Value { types, .. })) => {
                        ValuePath::root(value, types)?
                    }
                    _ => Vec::new(),
                };
                self.draft = original.cloned();
                self.path = 0;
                self.refresh_input();
            }
            let entry = self.entries.get(self.selected).ok_or("请选择实例参数")?;
            let (operation, arguments) = match &entry.editor {
                SlotEditorKind::Value { .. } => {
                    if reset {
                        ("behavior.slot_initial_remove", BTreeMap::new())
                    } else {
                        (
                            "behavior.slot_initial_set",
                            [(
                                name("behavior.value")?,
                                blueprint_editor::behavior::author_value_semantic(
                                    self.draft.as_ref().ok_or("实例值已退休")?,
                                ),
                            )]
                            .into(),
                        )
                    }
                }
                SlotEditorKind::Resource(_) | SlotEditorKind::Local(_) => {
                    let value = self
                        .choices()
                        .get(self.choice.ok_or("请选择合法目标")?)
                        .ok_or("目标已退休")?
                        .1
                        .clone();
                    if matches!(entry.editor, SlotEditorKind::Resource(_)) {
                        (
                            "behavior.resource_bind",
                            [(name("behavior.resource")?, value)].into(),
                        )
                    } else {
                        (
                            "behavior.local_bind",
                            [(name("behavior.target")?, value)].into(),
                        )
                    }
                }
            };
            return Ok(Some(Some(SlotRequest {
                target: entry.target.clone(),
                operation: name(operation)?,
                arguments,
            })));
        }
        Ok(None)
    }
}

impl SlotInspector {
    pub fn has_composition(&self, scene: &eui::UiScene) -> bool {
        projection::read(scene, self.controls.value, |input: &TextInput| {
            !input.preedit().is_empty()
        })
        .unwrap_or(false)
    }
}

#[cfg(test)]
#[path = "slot_library_type_tests.rs"]
mod library_type_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn scalar_components_require_exact_width_and_finite_values() {
        let vector = AuthorValue::Vector([0.; 3]);
        let color = AuthorValue::Color([0.; 4]);
        assert_eq!(
            parse_scalar(&vector, " 1, -2, 3.5 ").unwrap(),
            AuthorValue::Vector([1., -2., 3.5])
        );
        assert_eq!(
            parse_scalar(&color, "0,0.5,1,1").unwrap(),
            AuthorValue::Color([0., 0.5, 1., 1.])
        );
        for invalid in ["1,2", "1,2,3,", "NaN,2,3", "1,,3", "1,2,3,4"] {
            assert!(parse_scalar(&vector, invalid).is_err());
        }
        for invalid in ["1,2,3", "1,2,3,4,5", "1,2,3,1e50", "1,2,3,-inf"] {
            assert!(parse_scalar(&color, invalid).is_err());
        }
    }

    fn selection(id: eui::WidgetId, index: usize) -> UiAction {
        UiAction::new(id, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::Text(index.to_string())),
        })
    }
    #[test]
    fn unchanged_nested_default_projection_keeps_mesh_clean_with_invalid_draft() {
        let mut ids = SequenceIdGenerator::new(99123000);
        let asset: db::AssetId = ids.generate();
        let target = blueprint_editor::attachment_authoring::slot_member_ref(
            asset.into_raw(),
            ids.generate(),
            "variables",
            ids.generate::<blueprint_editor::VariableId>(),
        );
        let (root, mut form) = SlotInspector::new(
            vec![SlotEntry {
                target,
                label: "default".into(),
                editor: SlotEditorKind::Value {
                    ty: PinType::Number,
                    value: AuthorValue::Number(2.),
                    types: SlotTypes::default(),
                },
            }],
            &Theme::default(),
        )
        .unwrap();
        form.set_declaration_mode();
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<OverlayPanel id="host"/>"#,
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let host = ui.output().id("host").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(host, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .unwrap();
            });
        let field = form.template.id("slot-value").unwrap();
        form.action(
            &UiAction::new(field, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("invalid-number".into())),
        )
        .unwrap();
        assert!(form.error.is_some());
        form.sync(&mut ui, true, "ready");
        let size = math::Vec2::new(480., 600.);
        for _ in 0..2 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        for _ in 0..3 {
            form.sync(&mut ui, true, "ready");
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(
                !frame.mesh_changed,
                "stable invalid default must not repaint"
            );
            ui.runtime()
                .scene()
                .with_widget(field, |w| {
                    assert_eq!(
                        w.as_any().downcast_ref::<TextInput>().unwrap().text(),
                        "invalid-number"
                    )
                })
                .unwrap();
        }
    }
    fn array_entry(items: usize, seed: u128) -> SlotEntry {
        let mut ids = SequenceIdGenerator::new(seed);
        let asset: db::AssetId = ids.generate();
        let id = ids.generate();
        let ty = PinType::NamedType(id);
        SlotEntry {
            target: blueprint_editor::attachment_authoring::slot_member_ref(
                asset.into_raw(),
                ids.generate(),
                "variables",
                ids.generate::<blueprint_editor::VariableId>(),
            ),
            label: "Counts".into(),
            editor: SlotEditorKind::Value {
                ty,
                value: AuthorValue::Array {
                    ty,
                    items: vec![AuthorValue::Integer(1); items],
                },
                types: SlotTypes {
                    local: vec![TypeDeclaration {
                        id,
                        name: "Counts".into(),
                        body: TypeDeclarationKind::Array {
                            element_numeric: None,
                            element: PinType::Integer,
                            max_items: 4096,
                        },
                    }],
                    ..Default::default()
                },
            },
        }
    }

    #[test]
    fn rejected_entry_change_preserves_the_previous_path_and_unconfirmed_input() {
        let theme = Theme::default();
        let (_, mut form) = SlotInspector::new(
            vec![array_entry(1, 104100), array_entry(4096, 105100)],
            &theme,
        )
        .unwrap();
        form.action(&selection(form.template.id("slot-path").unwrap(), 1))
            .unwrap();
        form.take_rebuild(&theme);
        form.action(
            &UiAction::new(
                form.template.id("slot-value").unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(UiActionValue::Text("19".into())),
        )
        .unwrap();
        let candidate = form.value_candidate().unwrap();
        let result = form.action(&selection(form.template.id("slot-entry").unwrap(), 1));
        assert!(result.is_err_and(|error| error.contains("4096")));
        assert_eq!((form.selected, form.path), (0, 1));
        assert_eq!(form.current(), Some(&AuthorValue::Integer(19)));
        assert_eq!(form.input, "19");
        assert!(form.dirty);
        assert!(!form.needs_rebuild());
        assert_eq!(form.value_candidate().unwrap(), candidate);
    }

    #[test]
    fn rejected_append_preserves_clean_draft_and_all_existing_paths() {
        let (_, mut form) =
            SlotInspector::new(vec![array_entry(4095, 106100)], &Theme::default()).unwrap();
        let original = form.value_candidate().unwrap();
        let result = form.action(&UiAction::new(
            form.template.id("slot-add").unwrap(),
            UiActionKind::Activated,
        ));
        assert!(result.is_err_and(|error| error.contains("4096")));
        assert!(!form.dirty);
        assert!(!form.needs_rebuild());
        assert_eq!(form.paths.len(), 4096);
        assert_eq!(form.value_candidate().unwrap(), original);
    }

    #[test]
    fn nested_array_draft_is_typed_bounded_and_one_confirmed_request() {
        let mut ids = SequenceIdGenerator::new(99123100);
        let asset: db::AssetId = ids.generate();
        let slot = ids.generate();
        let variable: blueprint_editor::VariableId = ids.generate();
        let ty = ids.generate();
        let target = blueprint_editor::attachment_authoring::slot_member_ref(
            asset.into_raw(),
            slot,
            "variables",
            variable,
        );
        let types = SlotTypes {
            local: vec![TypeDeclaration {
                id: ty,
                name: "Counts".into(),
                body: TypeDeclarationKind::Array {
                    element_numeric: None,
                    element: PinType::Integer,
                    max_items: 2,
                },
            }],
            ..Default::default()
        };
        let original = AuthorValue::Array {
            ty: PinType::NamedType(ty),
            items: vec![],
        };
        let (_, mut form) = SlotInspector::new(
            vec![SlotEntry {
                target: target.clone(),
                label: "Counts".into(),
                editor: SlotEditorKind::Value {
                    ty: PinType::NamedType(ty),
                    value: original.clone(),
                    types,
                },
            }],
            &Theme::default(),
        )
        .unwrap();
        let add = form.template.id("slot-add").unwrap();
        assert!(matches!(
            form.action(&UiAction::new(add, UiActionKind::Activated))
                .unwrap(),
            Some(None)
        ));
        form.take_rebuild(&Theme::default());
        assert_eq!(
            match &form.entries[0].editor {
                SlotEditorKind::Value { value, .. } => value,
                _ => unreachable!(),
            },
            &original
        );
        let old = form.template.id("slot-value").unwrap();
        form.action(&selection(form.template.id("slot-path").unwrap(), 1))
            .unwrap();
        form.take_rebuild(&Theme::default());
        assert!(
            form.action(
                &UiAction::new(old, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("999".into()))
            )
            .unwrap()
            .is_none()
        );
        let field = form.template.id("slot-value").unwrap();
        form.action(
            &UiAction::new(field, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("12".into())),
        )
        .unwrap();
        let request = form
            .action(&UiAction::new(
                form.template.id("slot-apply").unwrap(),
                UiActionKind::Activated,
            ))
            .unwrap()
            .flatten()
            .unwrap();
        assert_eq!(request.target, target);
        assert_eq!(request.operation.as_str(), "behavior.slot_initial_set");
        let value = blueprint_editor::behavior::parse_author_value(
            &request.arguments[&name("behavior.value").unwrap()],
        )
        .unwrap();
        assert_eq!(
            value,
            AuthorValue::Array {
                ty: PinType::NamedType(ty),
                items: vec![AuthorValue::Integer(12)]
            }
        );
        form.action(&UiAction::new(
            form.template.id("slot-cancel").unwrap(),
            UiActionKind::Activated,
        ))
        .unwrap();
        assert_eq!(form.draft, Some(original));
    }
    #[test]
    fn invalid_numeric_candidate_cannot_confirm_and_source_choice_stays_typed() {
        let mut ids = SequenceIdGenerator::new(99123200);
        let asset: db::AssetId = ids.generate();
        let target = blueprint_editor::attachment_authoring::slot_member_ref(
            asset.into_raw(),
            ids.generate(),
            "variables",
            ids.generate::<blueprint_editor::VariableId>(),
        );
        let (_, mut form) = SlotInspector::new(
            vec![SlotEntry {
                target,
                label: "count".into(),
                editor: SlotEditorKind::Value {
                    ty: PinType::Number,
                    value: AuthorValue::Number(2.),
                    types: Default::default(),
                },
            }],
            &Theme::default(),
        )
        .unwrap();
        form.action(
            &UiAction::new(
                form.template.id("slot-value").unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(UiActionValue::Text("NaN".into())),
        )
        .unwrap();
        assert!(
            form.action(&UiAction::new(
                form.template.id("slot-apply").unwrap(),
                UiActionKind::Activated
            ))
            .is_err()
        );
        assert_eq!(form.draft, Some(AuthorValue::Number(2.)));
    }
}

#[cfg(test)]
#[path = "slot_numeric_presentation_tests.rs"]
mod numeric_presentation_tests;
