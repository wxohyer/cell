//! Typed Slot Draft editor. Nested paths come from validated metadata, never raw IDs.
use blueprint_editor::{
    AuthorValue, BlueprintDefinition, FieldId, ImportId, LibraryImport, LibraryImportId, PinType,
    PublicInterfaceSignature, TypeDeclaration, TypeDeclarationKind, VariantId,
};
use cell_semantics::{SemanticName, SemanticRef, SemanticValue};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    Button, DeclarativeUi, SelectOption, TextInput, Theme, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetRef,
};
use std::collections::BTreeMap;
thread_local! {static FORM:ParsedTemplate=ParsedTemplate::parse("blueprint","slot-inspector",1,include_str!("../ui/slot-inspector.eui.xml"),"").expect("slot template");}
#[derive(Clone, Default)]
pub struct SlotTypes {
    pub local: Vec<TypeDeclaration>,
    pub imported: BTreeMap<ImportId, Vec<TypeDeclaration>>,
    /// Complete readonly descriptors; presence does not prove an implementation is installed.
    pub libraries: Vec<LibraryImport>,
    /// Public forwarding retains both the outer import and real library import identity.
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
                // ImportedType has no inner source selector. Preserve the existing
                // explicit ambiguity refusal rather than flattening two origins.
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
    /// For an actual readonly export signature before an outer public import is authored.
    pub fn from_public_signature(signature: &PublicInterfaceSignature) -> Result<Self, String> {
        signature.validate().map_err(|e| e.to_string())?;
        let mut imported: BTreeMap<ImportId, Vec<TypeDeclaration>> = BTreeMap::new();
        for contract in &signature.required_import_types {
            // Validation has already rejected TypeId ambiguity across origins.
            // Forwarding may legitimately use one outer import for disjoint
            // Definition closures; its complete signature retains their sources.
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
                    // Only actual ports authorize this exporter-inner address.
                    // Retain its whole contract for nested/default declarations.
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
#[derive(Clone)]
struct ValuePath {
    parts: Vec<PathPart>,
    label: String,
}
#[derive(Clone)]
pub struct SlotRequest {
    pub target: SemanticRef,
    pub operation: SemanticName,
    pub arguments: BTreeMap<SemanticName, SemanticValue>,
}
pub struct SlotInspector {
    template: TemplateInstance,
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
fn name(s: &str) -> SemanticName {
    s.parse().unwrap()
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
            let v = text
                .split(',')
                .map(|s| s.trim().parse::<f32>().map_err(|_| "颜色需要四个有限数值"))
                .collect::<Result<Vec<_>, _>>()?;
            if v.len() != 4 || v.iter().any(|v| !v.is_finite()) {
                return Err("颜色需要四个有限数值".into());
            }
            AuthorValue::Color(v.try_into().unwrap())
        }
        AuthorValue::Vector(_) => {
            let v = text
                .split(',')
                .map(|s| s.trim().parse::<f64>().map_err(|_| "向量需要三个有限数值"))
                .collect::<Result<Vec<_>, _>>()?;
            if v.len() != 3 || v.iter().any(|v| !v.is_finite()) {
                return Err("向量需要三个有限数值".into());
            }
            AuthorValue::Vector(v.try_into().unwrap())
        }
        _ => return Err("请使用受约束的类型或对象选择".into()),
    })
}
impl SlotInspector {
    pub fn new(entries: Vec<SlotEntry>, theme: &Theme) -> Result<(WidgetRef, Self), String> {
        if entries.len() > 1024 {
            return Err("参数数量超出 1024 项预算".into());
        }
        let mut template = FORM
            .with(|p| p.instantiate(&eui::WidgetFactoryRegistry::new(), theme))
            .map_err(|e| e.to_string())?;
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
        self.rebuild = false;
        self.template = FORM
            .with(|p| p.instantiate(&eui::WidgetFactoryRegistry::new(), theme))
            .expect("validated slot template");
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
        self.dirty
            || scene
                .with_widget(self.template.id("slot-value").unwrap(), |w| {
                    w.as_any()
                        .downcast_ref::<TextInput>()
                        .is_some_and(|t| !t.preedit().is_empty())
                })
                .unwrap_or(false)
    }
    /// End only local IME/edit qualification; an outer Host may still own the
    /// exact source/model of a submitted or unknown request.
    pub fn retire_input_composition(&mut self, ui: &mut DeclarativeUi) {
        if let Some(id) = self.template.id("slot-value") {
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
    }
    fn select(&mut self, index: usize) -> Result<(), String> {
        self.selected = index;
        self.rebuild = true;
        self.draft = match self.entries.get(index).map(|e| &e.editor) {
            Some(SlotEditorKind::Value { value, .. }) => Some(value.clone()),
            _ => None,
        };
        self.choice = self.baseline_choices.get(index).copied().flatten();
        self.path = 0;
        self.dirty = false;
        self.error = None;
        self.rebuild_paths()?;
        self.refresh_input();
        if self.draft.is_none() {
            self.choice = self.baseline_choices.get(index).copied().flatten();
        }
        Ok(())
    }
    fn rebuild_paths(&mut self) -> Result<(), String> {
        self.paths.clear();
        if let Some(value) = &self.draft {
            let types = match &self.entries[self.selected].editor {
                SlotEditorKind::Value { types, .. } => types,
                _ => unreachable!(),
            };
            let mut work = vec![(Vec::new(), "值".to_string(), value)];
            while let Some((parts, label, value)) = work.pop() {
                if self.paths.len() >= 4096 {
                    return Err("值路径超出 4096 项预算".into());
                }
                self.paths.push(ValuePath {
                    parts: parts.clone(),
                    label: label.clone(),
                });
                match value {
                    AuthorValue::Array { items, .. } => {
                        for (i, value) in items.iter().enumerate().rev() {
                            let mut child = parts.clone();
                            child.push(PathPart::Index(i));
                            work.push((child, format!("{label}[{i}]"), value));
                        }
                    }
                    AuthorValue::Struct { ty, fields } => {
                        for (id, value) in fields.iter().rev() {
                            let field_name = declaration(types, *ty)
                                .and_then(|(d, _)| match &d.body {
                                    TypeDeclarationKind::Struct { fields } => {
                                        fields.iter().find(|f| f.id == *id).map(|f| f.name.as_str())
                                    }
                                    _ => None,
                                })
                                .unwrap_or("字段");
                            let mut child = parts.clone();
                            child.push(PathPart::Field(*id));
                            work.push((child, format!("{label}.{field_name}"), value));
                        }
                    }
                    _ => {}
                }
            }
        }
        if self.path >= self.paths.len() {
            self.path = 0;
        }
        Ok(())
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
        let SlotEditorKind::Value { ty, types, .. } = &self.entries.get(self.selected)?.editor
        else {
            return None;
        };
        let mut ty = *ty;
        for part in &self.paths.get(self.path)?.parts {
            let (declaration, import) = declaration(types, ty)?;
            ty = match (part, &declaration.body) {
                (PathPart::Index(_), TypeDeclarationKind::Array { element, .. }) => {
                    qualify(*element, import)
                }
                (PathPart::Field(id), TypeDeclarationKind::Struct { fields }) => {
                    qualify(fields.iter().find(|f| f.id == *id)?.data_type, import)
                }
                _ => return None,
            };
        }
        Some(ty)
    }
    // Presentation follows the actual declaration width. The candidate keeps
    // its complete bits; ordinary binary64 and Vector never get shortened as f32.
    fn current_numeric(&self) -> Option<&blueprint_editor::NumericContract> {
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
        numeric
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
        use crate::form_projection as projection;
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
            projection::label(
                scene,
                self.template.id("slot-heading").unwrap(),
                "声明默认值",
            );
            for (key, label) in [
                ("slot-apply", "暂存默认值"),
                ("slot-reset", "恢复声明值"),
                ("slot-cancel", "取消默认值修改"),
            ] {
                projection::update::<Button>(
                    scene,
                    self.template.id(key).unwrap(),
                    |w| w.label() != label,
                    |w| w.set_label(label),
                );
            }
        }
        for (key, options, index) in [
            (
                "slot-entry",
                self.entries
                    .iter()
                    .map(|e| e.label.clone())
                    .collect::<Vec<_>>(),
                (!self.entries.is_empty()).then_some(self.selected),
            ),
            (
                "slot-path",
                self.paths.iter().map(|p| p.label.clone()).collect(),
                (!self.paths.is_empty()).then_some(self.path),
            ),
            (
                "slot-choice",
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
                enabled && !options.is_empty() && !(self.declaration_mode && key == "slot-entry");
            projection::select(
                scene,
                self.template.id(key).unwrap(),
                options,
                index,
                enabled,
            );
        }
        projection::input(
            scene,
            self.template.id("slot-value").unwrap(),
            &self.input,
            !enabled || self.current().and_then(scalar_text).is_none(),
        );
        for key in [
            "slot-apply",
            "slot-reset",
            "slot-cancel",
            "slot-add",
            "slot-remove",
        ] {
            let enabled = (enabled || key == "slot-cancel")
                && !self.entries.is_empty()
                && match key {
                    "slot-add" | "slot-remove" => {
                        matches!(self.current(), Some(AuthorValue::Array { .. }))
                    }
                    "slot-reset" => self.draft.is_some(),
                    "slot-apply" => self.error.is_none(),
                    _ => true,
                };
            projection::button(scene, self.template.id(key).unwrap(), enabled);
        }
        projection::label(
            scene,
            self.template.id("slot-status").unwrap(),
            self.error.as_deref().unwrap_or(status),
        );
    }
    pub fn is_navigation(&self, action: &UiAction) -> bool {
        action.kind == UiActionKind::SelectionChanged
            && ["slot-entry", "slot-path"]
                .iter()
                .any(|id| self.template.id(id) == Some(action.source))
            || action.kind == UiActionKind::Activated
                && self.template.id("slot-cancel") == Some(action.source)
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
            if Some(action.source) == self.template.id("slot-entry") {
                if self.declaration_mode {
                    return Ok(None);
                }
                if index >= self.entries.len() {
                    return Err("参数已退休".into());
                }
                self.select(index)?;
                return Ok(Some(None));
            }
            if Some(action.source) == self.template.id("slot-path") {
                if index >= self.paths.len() {
                    return Err("值路径已退休".into());
                }
                self.path = index;
                self.rebuild = true;
                self.refresh_input();
                return Ok(Some(None));
            }
            if Some(action.source) == self.template.id("slot-choice") {
                let choices = self.choices();
                let (_, choice) = choices.get(index).ok_or("参数选项已退休")?;
                if let Some(AuthorValue::Enum { ty, .. }) = self.current() {
                    let SemanticValue::Text(id) = choice else {
                        return Err("枚举选项错误".into());
                    };
                    let variant: VariantId = id.parse().map_err(|_| "枚举选项失效")?;
                    let new = AuthorValue::Enum { ty: *ty, variant };
                    *at_mut(self.draft.as_mut().unwrap(), &self.paths[self.path].parts).unwrap() =
                        new;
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
                    *at_mut(self.draft.as_mut().unwrap(), &self.paths[self.path].parts).unwrap() =
                        value;
                }
                self.choice = Some(index);
                self.dirty = true;
                return Ok(Some(None));
            }
        }
        if Some(action.source) == self.template.id("slot-value")
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Text(text) = &action.value
        {
            if text.len() > 16384 {
                return Err("字段文本超出预算".into());
            }
            self.input = text.clone();
            self.dirty = true;
            let result = parse_scalar(self.current().ok_or("值已退休")?, text);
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
                    *at_mut(self.draft.as_mut().unwrap(), &self.paths[self.path].parts).unwrap() =
                        value;
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
            return Ok(Some(None));
        }
        if action.kind != UiActionKind::Activated {
            return Ok(None);
        }
        if Some(action.source) == self.template.id("slot-cancel") {
            self.select(self.selected)?;
            return Ok(Some(None));
        }
        if Some(action.source) == self.template.id("slot-add")
            || Some(action.source) == self.template.id("slot-remove")
        {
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
            let add = Some(action.source) == self.template.id("slot-add");
            if add && items.len() >= max_items as usize {
                return Err("数组已达到声明容量".into());
            }
            let value = if add {
                Some(default_value_bounded(
                    types,
                    qualify(element, import),
                    0,
                    &mut 0,
                    element_numeric.as_ref(),
                )?)
            } else {
                None
            };
            let previous = self.draft.clone();
            let AuthorValue::Array { items, .. } =
                at_mut(self.draft.as_mut().unwrap(), &self.paths[self.path].parts).unwrap()
            else {
                unreachable!()
            };
            if let Some(value) = value {
                items.push(value);
            } else {
                items.pop();
            }
            self.dirty = true;
            if let Err(error) = self.rebuild_paths() {
                self.draft = previous;
                self.rebuild_paths()?;
                return Err(error);
            }
            self.rebuild = true;
            self.refresh_input();
            return Ok(Some(None));
        }
        if Some(action.source) == self.template.id("slot-apply")
            || Some(action.source) == self.template.id("slot-reset")
        {
            if let Some(error) = &self.error {
                return Err(error.clone());
            }
            let reset = Some(action.source) == self.template.id("slot-reset");
            if reset && self.staging {
                self.draft = self.original_values.get(self.selected).cloned().flatten();
                self.path = 0;
                self.rebuild_paths()?;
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
                                name("behavior.value"),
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
                            [(name("behavior.resource"), value)].into(),
                        )
                    } else {
                        (
                            "behavior.local_bind",
                            [(name("behavior.target"), value)].into(),
                        )
                    }
                }
            };
            return Ok(Some(Some(SlotRequest {
                target: entry.target.clone(),
                operation: name(operation),
                arguments,
            })));
        }
        Ok(None)
    }
}

impl SlotInspector {
    pub fn has_composition(&self, scene: &eui::UiScene) -> bool {
        scene
            .with_widget(self.template.id("slot-value").unwrap(), |w| {
                w.as_any()
                    .downcast_ref::<TextInput>()
                    .is_some_and(|input| !input.preedit().is_empty())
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
            &request.arguments[&name("behavior.value")],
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
