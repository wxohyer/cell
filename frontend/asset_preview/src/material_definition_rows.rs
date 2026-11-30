//! Mount state and visible field projection for the material definition Inspector.
use super::*;
use editor_ui_shared::{
    TemplateInstance,
    inspector::{InspectorChange, InspectorController, InspectorDomain, RowKey, RowSpec, RowState},
};
use eui::{
    Button, Checkbox, Collapse, ColorPicker, InputNumber, Label, Select, SelectOption, UiScene,
    WidgetVisibility, layout::Visibility,
};
use eui_components::inspector::{InspectorPanel, InspectorRow, register_row_factory};
use form::ColorField;
use std::collections::BTreeSet;

pub(super) type Subject = (ProjectId, AssetId, u64, u64);
type Key = RowKey<Subject>;

const ACTIONS: &str = "ma-author-actions";
pub(super) const APPLY: &str = "ma-author-apply";
pub(super) const CANCEL: &str = "ma-author-cancel";
const TEXTURES: &str = "textures";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Number,
    Select,
    Boolean,
    Color(ColorField),
}

#[derive(Clone, Copy)]
struct Field {
    name: &'static str,
    label: &'static str,
    kind: Kind,
}

const fn number(name: &'static str, label: &'static str) -> Field {
    Field {
        name,
        label,
        kind: Kind::Number,
    }
}

const fn select(name: &'static str, label: &'static str) -> Field {
    Field {
        name,
        label,
        kind: Kind::Select,
    }
}

const fn color(name: &'static str, label: &'static str, field: ColorField) -> Field {
    Field {
        name,
        label,
        kind: Kind::Color(field),
    }
}

const GROUPS: [(&str, &[Field]); 9] = [
    (
        "base",
        &[
            color("ma-author-base-color", "基础颜色", ColorField::Base),
            number("ma-author-metallic", "金属度"),
            number("ma-author-roughness", "粗糙度"),
            color("ma-author-emissive-color", "自发光", ColorField::Emissive),
            number("ma-author-normal-scale", "法线强度"),
            number("ma-author-occlusion", "遮蔽强度"),
        ],
    ),
    (
        "surface",
        &[
            select("ma-author-alpha", "透明方式"),
            number("ma-author-cutoff", "Alpha 截断"),
            Field {
                name: "ma-author-double-sided",
                label: "双面材质",
                kind: Kind::Boolean,
            },
        ],
    ),
    (
        "reflection",
        &[
            number("ma-author-ior", "折射率"),
            number("ma-author-specular-weight", "高光权重"),
            color("ma-author-specular-color", "高光颜色", ColorField::Specular),
        ],
    ),
    (
        "anisotropy",
        &[
            number("ma-author-anisotropy-strength", "强度"),
            number("ma-author-anisotropy-rotation", "方向（弧度）"),
        ],
    ),
    (
        "coat",
        &[
            number("ma-author-clearcoat-weight", "权重"),
            number("ma-author-clearcoat-roughness", "粗糙度"),
            number("ma-author-clearcoat-ior", "折射率"),
            color(
                "ma-author-clearcoat-tint",
                "染色",
                ColorField::ClearcoatTint,
            ),
        ],
    ),
    (
        "sheen",
        &[
            number("ma-author-sheen-weight", "权重"),
            number("ma-author-sheen-roughness", "纤维粗糙度"),
            color("ma-author-sheen-tint", "纤维染色", ColorField::SheenTint),
        ],
    ),
    (
        "transmission",
        &[
            select("ma-author-transmission-profile", "透射模型"),
            number("ma-author-transmission-factor", "透射量"),
            color(
                "ma-author-volume-color",
                "体积透过色",
                ColorField::VolumeAttenuation,
            ),
            number("ma-author-volume-distance", "衰减距离"),
        ],
    ),
    (
        "subsurface",
        &[
            number("ma-author-subsurface-weight", "权重"),
            number("ma-author-subsurface-radius-r", "自由程 R"),
            number("ma-author-subsurface-radius-g", "自由程 G"),
            number("ma-author-subsurface-radius-b", "自由程 B"),
            number("ma-author-subsurface-scale", "距离倍率"),
            number("ma-author-subsurface-anisotropy", "方向性"),
        ],
    ),
    (
        "hdr",
        &[
            number("ma-author-emissive-r", "自发光 R"),
            number("ma-author-emissive-g", "自发光 G"),
            number("ma-author-emissive-b", "自发光 B"),
            number("ma-author-specular-r", "高光 R"),
            number("ma-author-specular-g", "高光 G"),
            number("ma-author-specular-b", "高光 B"),
        ],
    ),
];

const TEXTURE_FIELDS: &[Field] = &[
    select("source", "纹理来源"),
    number("uv", "UV 通道"),
    number("offset-x", "偏移 U"),
    number("offset-y", "偏移 V"),
    number("scale-x", "缩放 U"),
    number("scale-y", "缩放 V"),
    number("rotation", "旋转（弧度）"),
    select("wrap-u", "U 寻址"),
    select("wrap-v", "V 寻址"),
    select("min", "缩小过滤"),
    select("mag", "放大过滤"),
    select("mip", "Mip 过滤"),
];

struct Group {
    name: String,
    toggle: WidgetId,
    opened: bool,
    role: Option<&'static str>,
    fields: &'static [Field],
    panel: InspectorPanel<Key, TemplateInstance>,
    mounted: Vec<Key>,
}

impl Group {
    fn desired(
        &self,
        subject: Option<Subject>,
        view: WidgetId,
        generation: u64,
        options: u64,
    ) -> Vec<Key> {
        if let Some(subject) = subject {
            self.fields
                .iter()
                .map(|field| {
                    let name = self.field_name(field);
                    let variant = if self.role.is_some() && field.name == "source" {
                        format!("{:?}-{generation}-{options}", field.kind)
                    } else {
                        format!("{:?}-{generation}", field.kind)
                    };
                    Key::new(view, [subject], name, variant)
                })
                .collect()
        } else {
            Vec::new()
        }
    }

    fn field_name(&self, field: &Field) -> String {
        match self.role {
            Some(role) => format!("ma-texture-{role}-{}", field.name),
            None => field.name.into(),
        }
    }

    fn field(&self, key: &Key) -> Field {
        let name = self.role.map_or(key.field.as_str(), |role| {
            key.field
                .strip_prefix("ma-texture-")
                .and_then(|name| name.strip_prefix(role))
                .and_then(|name| name.strip_prefix('-'))
                .expect("bound texture field")
        });
        *self
            .fields
            .iter()
            .find(|field| field.name == name)
            .expect("bound material field")
    }
}

#[derive(Clone, Copy)]
pub(super) struct Control {
    pub id: WidgetId,
    pub kind: Kind,
}

#[derive(Default)]
pub(super) struct MountChanges {
    pub mounted: BTreeSet<String>,
    pub unmounted: usize,
    pub groups: usize,
}

pub(super) struct Rows {
    pub view: WidgetId,
    sections: WidgetId,
    textures_toggle: WidgetId,
    textures_opened: bool,
    groups: Vec<Group>,
    actions: InspectorPanel<Key, TemplateInstance>,
    pub actions_ids: Option<[WidgetId; 2]>,
    pub fields: BTreeMap<String, Control>,
    owners: BTreeMap<WidgetId, String>,
    pub retired: VecDeque<WidgetId>,
    controller: InspectorController<FieldValues<'static>>,
    culling_configured: bool,
}

impl Rows {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |id: &str| {
            output.id(id).ok_or_else(|| DeclarativeError::Build {
                tag: "MaterialDefinitionInspector".into(),
                message: format!("missing {id}"),
            })
        };
        let group = |name: &str, role: Option<&'static str>, fields| {
            Ok(Group {
                name: name.into(),
                toggle: id(&format!("ma-group-{name}-toggle"))?,
                opened: matches!(name, "base" | "surface"),
                role,
                fields,
                panel: InspectorPanel::new(id(&format!("ma-group-{name}-rows"))?),
                mounted: vec![],
            })
        };
        let groups =
            GROUPS
                .into_iter()
                .map(|(name, fields)| group(name, None, fields))
                .chain(form::ROLES.into_iter().map(|(_, role, _)| {
                    group(&format!("texture-{role}"), Some(role), TEXTURE_FIELDS)
                }))
                .collect::<Result<_, DeclarativeError>>()?;
        Ok(Self {
            view: id("ma-author-groups")?,
            sections: id("ma-author-sections")?,
            textures_toggle: id("ma-group-textures-toggle")?,
            textures_opened: false,
            groups,
            actions: InspectorPanel::new(id(ACTIONS)?),
            actions_ids: None,
            fields: BTreeMap::new(),
            owners: BTreeMap::new(),
            retired: VecDeque::new(),
            controller: Default::default(),
            culling_configured: false,
        })
    }

    pub fn control_id(&self, name: &str) -> Option<WidgetId> {
        if let Some(control) = self.fields.get(name) {
            return Some(control.id);
        }
        match name {
            APPLY => Some(self.actions_ids?[0]),
            CANCEL => Some(self.actions_ids?[1]),
            "ma-group-textures-toggle" => Some(self.textures_toggle),
            _ => {
                let group = name.strip_prefix("ma-group-")?.strip_suffix("-toggle")?;
                self.groups
                    .iter()
                    .find(|g| g.name == group)
                    .map(|g| g.toggle)
            }
        }
    }

    pub fn field_for_widget(&self, id: WidgetId) -> Option<&str> {
        self.owners.get(&id).map(String::as_str)
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.groups
            .iter_mut()
            .flat_map(|group| group.panel.rows_mut())
            .chain(self.actions.rows_mut())
            .map(TemplateInstance::output_mut)
            .collect()
    }

    pub fn toggle(
        &mut self,
        scene: &mut UiScene,
        action: &UiAction,
        visible: bool,
    ) -> Option<bool> {
        let opened = match action.kind {
            UiActionKind::Expanded => true,
            UiActionKind::Collapsed => false,
            _ => return None,
        };
        let UiActionValue::Expansion { key, .. } = &action.value else {
            return None;
        };
        let state = if action.source == self.textures_toggle && key == TEXTURES {
            &mut self.textures_opened
        } else {
            let group = self
                .groups
                .iter_mut()
                .find(|g| g.toggle == action.source && &g.name == key)?;
            if group.role.is_some() && !self.textures_opened {
                return Some(false);
            }
            &mut group.opened
        };
        if !visible || *state == opened {
            return Some(false);
        }
        *state = opened;
        if scene.with_widget(action.source, |widget| {
            widget
                .as_any()
                .downcast_ref::<Collapse>()
                .unwrap()
                .item(key)
                .unwrap()
                .is_expanded()
        }) != Some(opened)
        {
            scene.with_widget_mut_preserving_structure(action.source, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Collapse>()
                    .unwrap()
                    .set_expanded(key, opened);
            });
        }
        Some(true)
    }

    pub fn reconcile(
        &mut self,
        ui: &mut DeclarativeUi,
        subject: Option<Subject>,
        generation: u64,
        options: u64,
    ) -> Result<MountChanges, DeclarativeError> {
        let theme = ui.theme();
        let scene = ui.runtime_mut().scene_mut();
        if !self.culling_configured {
            scene.with_widget_mut_preserving_structure(self.view, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::VBox>()
                    .unwrap()
                    .set_viewport_culling(true);
            });
            self.culling_configured = true;
        }
        set_visible(scene, self.sections, subject.is_some());

        let action_key =
            subject.map(|subject| Key::new(self.view, [subject], ACTIONS, generation.to_string()));
        let actions_changed = self
            .actions
            .reconcile(scene, action_key.as_slice(), |_| action_row(&theme))?;

        let mut result = MountChanges::default();
        for group in &mut self.groups {
            let shown = group.opened && (group.role.is_none() || self.textures_opened);
            let desired = group.desired(subject.filter(|_| shown), self.view, generation, options);
            let fields = group.fields;
            let role = group.role;
            if group.panel.reconcile(scene, &desired, |key| {
                let name = role.map_or(key.field.as_str(), |role| {
                    key.field
                        .strip_prefix("ma-texture-")
                        .and_then(|v| v.strip_prefix(role))
                        .and_then(|v| v.strip_prefix('-'))
                        .expect("bound texture field")
                });
                let field = fields
                    .iter()
                    .find(|field| field.name == name)
                    .expect("bound material field");
                field_row(&theme, &key.field, *field)
            })? {
                result.groups += 1;
                result.mounted.extend(
                    desired
                        .iter()
                        .filter(|key| !group.mounted.contains(key))
                        .map(|key| key.field.clone()),
                );
                result.unmounted += group
                    .mounted
                    .iter()
                    .filter(|key| !desired.contains(key))
                    .count();
                group.mounted = desired;
            }
        }

        if result.groups > 0 || actions_changed {
            let old = std::mem::take(&mut self.owners);
            self.fields.clear();
            for group in &mut self.groups {
                for key in &group.mounted {
                    let kind = group.field(key).kind;
                    let template = group.panel.row(key).expect("mounted material field");
                    let id = template.id("ma-row-editor").expect("material row editor");
                    self.fields.insert(key.field.clone(), Control { id, kind });
                    self.owners.insert(id, key.field.clone());
                }
            }
            self.actions_ids = action_key.as_ref().map(|key| {
                let template = self.actions.row(key).expect("mounted material actions");
                [APPLY, CANCEL].map(|name| {
                    let id = template.id(name).expect("material action widget");
                    self.owners.insert(id, name.into());
                    id
                })
            });
            for (id, _) in old {
                if !self.owners.contains_key(&id) {
                    self.retired.push_back(id);
                }
            }
            while self.retired.len() > 256 {
                self.retired.pop_front();
            }
            let specs: Vec<_> = self
                .groups
                .iter()
                .flat_map(|group| {
                    group.mounted.iter().map(|key| {
                        let mut dependencies = vec![key.field.clone()];
                        if key.field == "ma-author-cutoff" {
                            dependencies.push("ma-author-alpha".into());
                        }
                        if let Some(role) = group.role
                            && !key.field.ends_with("-source")
                        {
                            dependencies.push(format!("ma-texture-{role}-binding"));
                        }
                        if let Kind::Color(color) = group.field(key).kind {
                            dependencies
                                .extend(color.exact_channels().iter().map(|key| (*key).into()));
                        }
                        if group.name == "hdr" {
                            let color = if ColorField::Emissive
                                .exact_channels()
                                .contains(&key.field.as_str())
                            {
                                "ma-author-emissive-color"
                            } else {
                                "ma-author-specular-color"
                            };
                            dependencies.push(color.into());
                        }
                        RowSpec {
                            key: key.clone(),
                            dependencies,
                        }
                    })
                })
                .collect();
            self.controller.set_rows(&specs);
        }
        Ok(result)
    }

    pub fn project(
        &mut self,
        scene: &mut UiScene,
        values: Values<'_>,
        change: InspectorChange<'_, String>,
        written: &mut Option<BTreeSet<String>>,
    ) -> (usize, usize) {
        let mut writes = 0;
        let fields = &self.fields;
        let work =
            self.controller
                .refresh_from(&FieldValues { values, fields }, change, |key, state| {
                    if write_row(scene, fields[&key.field].id, &state.value, false) {
                        writes += 1;
                        if let Some(written) = written {
                            written.insert(key.field.clone());
                        }
                    }
                });
        (work.reads, writes)
    }

    pub fn restore(
        &self,
        scene: &mut UiScene,
        values: Values<'_>,
        field: &str,
        reset_input: bool,
    ) -> (usize, usize) {
        let Some(control) = self.fields.get(field) else {
            return (0, 0);
        };
        let value = values.read(field, control.kind);
        (
            1,
            usize::from(write_row(scene, control.id, &value, reset_input)),
        )
    }

    pub fn set_actions(&self, scene: &mut UiScene, enabled: bool, has_draft: bool) -> usize {
        let Some(ids) = self.actions_ids else {
            return 0;
        };
        ids.into_iter()
            .zip([enabled, enabled && has_draft])
            .filter(|(id, enabled)| {
                if scene.with_widget(*id, |w| {
                    w.as_any().downcast_ref::<Button>().unwrap().is_enabled()
                }) == Some(*enabled)
                {
                    return false;
                }
                scene
                    .with_widget_mut_preserving_structure(*id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<Button>()
                            .unwrap()
                            .set_enabled(*enabled);
                    })
                    .is_some()
            })
            .count()
    }

    pub fn segment_visible(&self, name: &str) -> bool {
        self.groups.iter().any(|group| {
            group.opened
                && (group.role.is_none() || self.textures_opened)
                && group.mounted.iter().any(|key| key.field == name)
        })
    }
}

pub(super) struct Values<'a> {
    pub edit: &'a MaterialDefinitionEdit,
    pub textures: &'a [MaterialTextureOption],
    pub enabled: bool,
    pub segment: Option<&'a str>,
}

#[derive(PartialEq)]
pub(super) enum Value {
    Number {
        value: f64,
        enabled: bool,
        editing: bool,
    },
    Choice {
        options: Vec<SelectOption>,
        selected: Option<String>,
        enabled: bool,
    },
    Color {
        swatch: math::Color32,
        enabled: bool,
        editing: bool,
    },
    Boolean {
        checked: bool,
        enabled: bool,
    },
}

struct FieldValues<'a> {
    values: Values<'a>,
    fields: &'a BTreeMap<String, Control>,
}

impl InspectorDomain for FieldValues<'_> {
    type Key = Key;
    type Dependency = String;
    type Value = Value;

    fn read_row(&self, key: &Key) -> Option<RowState<Value>> {
        let kind = self.fields.get(&key.field)?.kind;
        Some(RowState {
            value: self.values.read(&key.field, kind),
        })
    }
}

impl Values<'_> {
    fn read(&self, key: &str, kind: Kind) -> Value {
        match kind {
            Kind::Number => {
                let value = form::number(self.edit, key);
                let allowed = value.is_some()
                    && (key != "ma-author-cutoff"
                        || matches!(self.edit.alpha, AlphaMode::Mask { .. }));
                Value::Number {
                    value: value.unwrap_or(0.),
                    enabled: self.enabled && allowed,
                    editing: self.segment == Some(key),
                }
            }
            Kind::Select => {
                let (options, selected, allowed) = form::options(self.edit, key, self.textures);
                Value::Choice {
                    options,
                    selected: (!selected.is_empty()).then_some(selected),
                    enabled: self.enabled && allowed,
                }
            }
            Kind::Color(color) => Value::Color {
                swatch: color.swatch(self.edit),
                enabled: self.enabled,
                editing: self.segment == Some(key),
            },
            Kind::Boolean => Value::Boolean {
                checked: self.edit.double_sided,
                enabled: self.enabled,
            },
        }
    }
}

fn write_row(scene: &mut UiScene, id: WidgetId, value: &Value, reset_input: bool) -> bool {
    let differs = scene.with_widget(id, |widget| match value {
        Value::Number {
            value,
            enabled,
            editing,
        } => {
            let input = widget.as_any().downcast_ref::<InputNumber>().unwrap();
            reset_input || input.is_enabled() != *enabled || (!editing && input.value() != *value)
        }
        Value::Choice {
            options,
            selected,
            enabled,
        } => {
            let input = widget.as_any().downcast_ref::<Select>().unwrap();
            input.options() != options.as_slice()
                || input.value() != selected.as_deref()
                || input.is_enabled() != *enabled
                || (reset_input && input.is_open())
        }
        Value::Color {
            swatch,
            enabled,
            editing,
        } => {
            let input = widget.as_any().downcast_ref::<ColorPicker>().unwrap();
            input.is_enabled() != *enabled
                || (!editing && input.value() != Some(*swatch))
                || (reset_input && (input.is_popup_visible() || input.has_unconfirmed_edit()))
        }
        Value::Boolean { checked, enabled } => {
            let input = widget.as_any().downcast_ref::<Checkbox>().unwrap();
            input.is_checked() != *checked || input.is_enabled() != *enabled
        }
    }) == Some(true);
    differs
        && scene
            .with_widget_mut_preserving_structure(id, |widget| match value {
                Value::Number {
                    value,
                    enabled,
                    editing,
                } => {
                    let input = widget.as_any_mut().downcast_mut::<InputNumber>().unwrap();
                    input.set_enabled(*enabled);
                    if !editing {
                        input.set_value(*value);
                    }
                    if reset_input {
                        input.cancel_edit();
                    }
                }
                Value::Choice {
                    options,
                    selected,
                    enabled,
                } => {
                    let input = widget.as_any_mut().downcast_mut::<Select>().unwrap();
                    if input.options() != options.as_slice() {
                        input.set_option_items(options.clone());
                    }
                    input.set_value(selected.as_deref());
                    input.set_enabled(*enabled);
                    if reset_input {
                        input.set_open(false);
                    }
                }
                Value::Color {
                    swatch,
                    enabled,
                    editing,
                } => {
                    let input = widget.as_any_mut().downcast_mut::<ColorPicker>().unwrap();
                    input.set_enabled(*enabled);
                    if !editing {
                        input.set_color(*swatch);
                    }
                    if reset_input {
                        input.retire_edit_candidate();
                        input.set_open(false);
                    }
                }
                Value::Boolean { checked, enabled } => {
                    let input = widget.as_any_mut().downcast_mut::<Checkbox>().unwrap();
                    input.set_checked(*checked);
                    input.set_enabled(*enabled);
                }
            })
            .is_some()
}

fn set_visible(scene: &mut UiScene, id: WidgetId, visible: bool) {
    let state = if visible {
        WidgetVisibility::Visible
    } else {
        WidgetVisibility::Collapsed
    };
    if scene.with_widget(id, |widget| widget.visibility()) != Some(state) {
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Visibility>()
                .unwrap()
                .set_visibility(state);
        });
    }
}

const ROW_CSS: &str = include_str!("../ui/material_inspector.eui.css");

thread_local! {
    static NUMBER_ROW: ParsedTemplate = ParsedTemplate::parse(
        "asset-preview", "material-number-row", 1, include_str!("../ui/material_number_row.eui.xml"), ROW_CSS,
    ).expect("valid material number row");
    static SELECT_ROW: ParsedTemplate = ParsedTemplate::parse(
        "asset-preview", "material-select-row", 1, include_str!("../ui/material_select_row.eui.xml"), ROW_CSS,
    ).expect("valid material select row");
    static COLOR_ROW: ParsedTemplate = ParsedTemplate::parse(
        "asset-preview", "material-color-row", 1, include_str!("../ui/material_color_row.eui.xml"), ROW_CSS,
    ).expect("valid material color row");
    static BOOLEAN_ROW: ParsedTemplate = ParsedTemplate::parse(
        "asset-preview", "material-boolean-row", 1, include_str!("../ui/material_boolean_row.eui.xml"), ROW_CSS,
    ).expect("valid material boolean row");
    static ACTION_ROW: ParsedTemplate = ParsedTemplate::parse(
        "asset-preview", "material-action-row", 1, include_str!("../ui/material_action_row.eui.xml"), ROW_CSS,
    ).expect("valid material action row");
}

fn field_row(
    theme: &eui::Theme,
    name: &str,
    field: Field,
) -> Result<InspectorRow<TemplateInstance>, DeclarativeError> {
    let mut factories = eui::WidgetFactoryRegistry::new();
    register_row_factory(&mut factories)?;
    let template = match field.kind {
        Kind::Number => &NUMBER_ROW,
        Kind::Select => &SELECT_ROW,
        Kind::Boolean => &BOOLEAN_ROW,
        Kind::Color(_) => &COLOR_ROW,
    };
    let mut row = template.with(|row| row.instantiate(&factories, theme))?;
    let ids = [
        row.id("ma-row-label").unwrap(),
        row.id("ma-row-editor").unwrap(),
    ];
    row.with_unmounted_root_mut(|root| {
        configure(root, ids, name, field);
    })
    .expect("unmounted material field");
    Ok(InspectorRow::new(row.take_root(), ids.to_vec(), row))
}

fn configure(
    widget: &mut dyn eui::Widget,
    [label, editor]: [WidgetId; 2],
    name: &str,
    field: Field,
) {
    if widget.id() == label {
        widget
            .as_any_mut()
            .downcast_mut::<Label>()
            .unwrap()
            .set_text(field.label);
    } else if widget.id() == editor
        && let Some(number) = widget.as_any_mut().downcast_mut::<InputNumber>()
    {
        use std::f64::consts::PI;
        let (min, max) = match name {
            "ma-author-anisotropy-rotation" => (Some(-PI), Some(PI)),
            "ma-author-subsurface-anisotropy" => (Some(-0.9), Some(0.9)),
            "ma-author-emissive-r"
            | "ma-author-emissive-g"
            | "ma-author-emissive-b"
            | "ma-author-normal-scale" => {
                number.set_step(0.1);
                (Some(0.), None)
            }
            "ma-author-metallic"
            | "ma-author-roughness"
            | "ma-author-occlusion"
            | "ma-author-anisotropy-strength"
            | "ma-author-transmission-factor"
            | "ma-author-sheen-weight"
            | "ma-author-sheen-roughness"
            | "ma-author-clearcoat-weight"
            | "ma-author-clearcoat-roughness"
            | "ma-author-subsurface-weight" => (Some(0.), Some(1.)),
            "ma-author-specular-r" | "ma-author-specular-g" | "ma-author-specular-b" => {
                (Some(0.), None)
            }
            _ => (None, None),
        };
        number.set_bounds(min, max);
    } else if widget.id() == editor
        && let Kind::Color(color) = field.kind
    {
        widget
            .as_any_mut()
            .downcast_mut::<ColorPicker>()
            .unwrap()
            .set_show_alpha(color.shows_alpha());
    } else {
        widget.visit_all_children_mut(&mut |child| configure(child, [label, editor], name, field));
    }
}

fn action_row(theme: &eui::Theme) -> Result<InspectorRow<TemplateInstance>, DeclarativeError> {
    let mut row =
        ACTION_ROW.with(|row| row.instantiate(&eui::WidgetFactoryRegistry::new(), theme))?;
    let ids = [APPLY, CANCEL].map(|name| row.id(name).expect("material action widget"));
    Ok(InspectorRow::new(row.take_root(), ids.to_vec(), row))
}

#[cfg(test)]
pub(super) fn field_names() -> Vec<String> {
    GROUPS
        .iter()
        .flat_map(|(_, fields)| fields.iter().map(|field| field.name.into()))
        .chain(form::ROLES.iter().flat_map(|(_, role, _)| {
            TEXTURE_FIELDS
                .iter()
                .map(move |field| format!("ma-texture-{role}-{}", field.name))
        }))
        .collect()
}
