//! Public views deliberately cannot carry a sensitive variable's raw snapshot.
use super::{
    CommandSpec, ControlValue, EntryFlags, EntryKind, EntrySnapshot, Permission, Persistence,
    SettingId, ValueConstraints, ValueKind, ValueSource, VariableSnapshot,
};

#[derive(Clone, Debug, PartialEq)]
pub enum ControlValueView {
    Visible(ControlValue),
    Redacted,
}

impl ControlValueView {
    pub fn display_text(&self) -> String {
        match self {
            Self::Visible(value) => value.display_text(),
            Self::Redacted => "<redacted>".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlVariableSpecView {
    pub id: SettingId,
    pub name: String,
    pub description: String,
    pub default: ControlValueView,
    pub constraints: Option<ValueConstraints>,
    pub read_permission: Permission,
    pub write_permission: Permission,
    pub flags: EntryFlags,
    pub persistence: Persistence,
    kind: ValueKind,
}

impl ControlVariableSpecView {
    pub fn kind(&self) -> ValueKind {
        self.kind
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlVariableView {
    pub spec: ControlVariableSpecView,
    pub value: ControlValueView,
    pub source: ValueSource,
    pub layers: Vec<(ValueSource, ControlValueView)>,
}

impl From<VariableSnapshot> for ControlVariableView {
    fn from(snapshot: VariableSnapshot) -> Self {
        let sensitive = snapshot.spec.flags.sensitive;
        let view = |value| {
            if sensitive {
                ControlValueView::Redacted
            } else {
                ControlValueView::Visible(value)
            }
        };
        let kind = snapshot.spec.kind();
        Self {
            spec: ControlVariableSpecView {
                id: snapshot.spec.id,
                name: snapshot.spec.name,
                description: snapshot.spec.description,
                default: view(snapshot.spec.default),
                constraints: (!sensitive).then_some(snapshot.spec.constraints),
                read_permission: snapshot.spec.read_permission,
                write_permission: snapshot.spec.write_permission,
                flags: snapshot.spec.flags,
                persistence: snapshot.spec.persistence,
                kind,
            },
            value: view(snapshot.value),
            source: snapshot.source,
            layers: snapshot
                .layers
                .into_iter()
                .map(|(source, value)| (source, view(value)))
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlEntryView {
    Variable(ControlVariableView),
    Command(CommandSpec),
}

impl ControlEntryView {
    pub fn name(&self) -> &str {
        match self {
            Self::Variable(value) => &value.spec.name,
            Self::Command(value) => &value.name,
        }
    }
    pub fn kind(&self) -> EntryKind {
        match self {
            Self::Variable(_) => EntryKind::Variable,
            Self::Command(_) => EntryKind::Command,
        }
    }
}

impl From<EntrySnapshot> for ControlEntryView {
    fn from(entry: EntrySnapshot) -> Self {
        match entry {
            EntrySnapshot::Variable(value) => Self::Variable(value.into()),
            EntrySnapshot::Command(value) => Self::Command(value),
        }
    }
}
