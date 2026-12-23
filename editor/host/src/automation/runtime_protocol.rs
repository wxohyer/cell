//! Strict public runtime identities. No private object string or unchecked UUID selector.
use super::BridgeError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum RuntimeUiScalar {
    Boolean(bool),
    Integer(i64),
    Number(f64),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimePointerButton {
    #[default]
    Primary,
    Secondary,
    Middle,
}

fn default_drag_steps() -> u8 {
    4
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuntimeUiAction {
    Focus,
    Activate,
    Submit,
    Toggle,
    ScrollIntoView,
    SetText {
        value: String,
    },
    SetValue {
        value: RuntimeUiScalar,
    },
    PointerDrag {
        from: [f32; 2],
        to: [f32; 2],
        #[serde(default)]
        button: RuntimePointerButton,
        #[serde(default = "default_drag_steps")]
        steps: u8,
    },
    PointerWheel {
        #[serde(default)]
        position: Option<[f32; 2]>,
        delta: [f32; 2],
    },
}
impl std::fmt::Debug for RuntimeUiAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Focus => "Focus",
            Self::Activate => "Activate",
            Self::Submit => "Submit",
            Self::Toggle => "Toggle",
            Self::ScrollIntoView => "ScrollIntoView",
            Self::SetText { .. } => "SetText([redacted])",
            Self::SetValue { .. } => "SetValue([redacted])",
            Self::PointerDrag { .. } => "PointerDrag",
            Self::PointerWheel { .. } => "PointerWheel",
        })
    }
}
impl RuntimeUiAction {
    pub fn validate(&self) -> Result<(), BridgeError> {
        if matches!(self,Self::SetValue{value:RuntimeUiScalar::Integer(value)} if value.unsigned_abs()>9_007_199_254_740_991)
        {
            return Err(BridgeError::new(
                "invalid_request",
                "UI integer must be exactly representable as a numeric UI value",
            ));
        }

        if matches!(self,Self::SetText{value} if value.len()>16384) {
            return Err(BridgeError::new(
                "budget_exceeded",
                "runtime input exceeds 16 KiB",
            ));
        }
        if matches!(self,Self::SetValue{value:RuntimeUiScalar::Number(value)} if !value.is_finite())
        {
            return Err(BridgeError::new(
                "invalid_request",
                "runtime numeric input must be finite",
            ));
        }
        if let Self::PointerDrag {
            from, to, steps, ..
        } = self
        {
            if !from.iter().chain(to.iter()).all(|v| v.is_finite()) {
                return Err(BridgeError::new(
                    "invalid_request",
                    "pointer_drag coordinates must be finite",
                ));
            }
            if !(1..=32).contains(steps) {
                return Err(BridgeError::new(
                    "invalid_request",
                    "pointer_drag steps must be in 1..=32",
                ));
            }
        }
        if let Self::PointerWheel { position, delta } = self {
            if !delta.iter().all(|v| v.is_finite())
                || position
                    .as_ref()
                    .is_some_and(|p| !p.iter().all(|v| v.is_finite()))
            {
                return Err(BridgeError::new(
                    "invalid_request",
                    "pointer_wheel coordinates and delta must be finite",
                ));
            }
        }
        Ok(())
    }
}
cell_id::define_id!(pub struct RuntimeObjectId("bpruntimeobject"));
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOwnerRef {
    pub run: blueprint::RunId,
    pub owner: blueprint::OwnerId,
    pub generation: u64,
}
impl From<blueprint::OwnerHandle> for RuntimeOwnerRef {
    fn from(value: blueprint::OwnerHandle) -> Self {
        Self {
            run: value.run,
            owner: value.owner,
            generation: value.generation,
        }
    }
}
impl From<RuntimeOwnerRef> for blueprint::OwnerHandle {
    fn from(value: RuntimeOwnerRef) -> Self {
        Self {
            run: value.run,
            owner: value.owner,
            generation: value.generation,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeInstanceRef {
    pub owner: RuntimeOwnerRef,
    pub instance: blueprint::BehaviorInstanceId,
    pub generation: u64,
}
impl From<blueprint::InstanceHandle> for RuntimeInstanceRef {
    fn from(value: blueprint::InstanceHandle) -> Self {
        Self {
            owner: value.owner.into(),
            instance: value.instance,
            generation: value.generation,
        }
    }
}
impl From<RuntimeInstanceRef> for blueprint::InstanceHandle {
    fn from(value: RuntimeInstanceRef) -> Self {
        Self {
            owner: value.owner.into(),
            instance: value.instance,
            generation: value.generation,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeObjectKind {
    UiWidget,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeObjectRef {
    pub owner: RuntimeOwnerRef,
    pub kind: RuntimeObjectKind,
    pub object: RuntimeObjectId,
    pub generation: u64,
}
impl RuntimeObjectRef {
    pub fn from_ui(value: blueprint::RuntimeObjectHandle) -> Result<Self, BridgeError> {
        if value.kind != blueprint::ObjectKind::UiWidget {
            return Err(BridgeError::new(
                "invalid_handle",
                "object is not a UI widget",
            ));
        }
        Ok(Self {
            owner: value.owner.into(),
            kind: RuntimeObjectKind::UiWidget,
            object: RuntimeObjectId::from_raw(value.object),
            generation: value.generation,
        })
    }
    pub fn handle(self) -> blueprint::RuntimeObjectHandle {
        blueprint::RuntimeObjectHandle {
            owner: self.owner.into(),
            kind: blueprint::ObjectKind::UiWidget,
            object: self.object.into_raw(),
            generation: self.generation,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuntimeIntent {
    #[serde(skip_deserializing)]
    HeadlessGraphTrial {
        selection: HeadlessTrialSelection,
    },
    Debug {
        control: super::DebugIntent,
    },
    CancelStart {
        sequence: u64,
    },
    Start {
        expected_revision: cell_project::ProjectRevision,
        #[serde(default)]
        debug: bool,
    },
    TestUi {
        asset: db::AssetId,
        expected_revision: cell_project::ProjectRevision,
    },
    Pause {
        run: blueprint::RunId,
    },
    Resume {
        run: blueprint::RunId,
    },
    Stop {
        run: blueprint::RunId,
    },
    #[serde(rename = "diagnostics_revoke")]
    RevokeDiagnostics {
        run: blueprint::RunId,
        expected_grant_generation: u64,
    },
    #[serde(rename = "ui_value_revoke")]
    RevokeUiValue {
        run: blueprint::RunId,
        expected_grant_generation: u64,
    },
    #[serde(rename = "scene_animator_revoke")]
    RevokeSceneAnimator {
        run: blueprint::RunId,
        expected_grant_generation: u64,
        access: cell_editor_protocol::wire_types::SceneAnimatorAccess,
    },
    #[serde(rename = "public_number_revoke")]
    RevokePublicNumber {
        run: blueprint::RunId,
        expected_grant_generation: u64,
        access: cell_editor_protocol::wire_types::PublicNumberAccess,
    },
    Observe {
        #[serde(deserialize_with = "required_optional_run")]
        run: Option<blueprint::RunId>,
    },
    UiObserve {
        owner: RuntimeOwnerRef,
    },
    UiPerform {
        owner: RuntimeOwnerRef,
        expected_generation: String,
        target: RuntimeObjectRef,
        action: RuntimeUiAction,
    },
    Interfaces {
        instance: RuntimeInstanceRef,
    },
}
fn required_optional_run<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<blueprint::RunId>, D::Error> {
    Option::<blueprint::RunId>::deserialize(deserializer)
}
impl RuntimeIntent {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::HeadlessGraphTrial { .. } => "run.graph_trial",
            Self::Debug { control } => control.operation(),
            Self::CancelStart { .. } => "run.cancel_start",
            Self::Start { .. } => "run.start",
            Self::TestUi { .. } => "run.test_ui",
            Self::Pause { .. } => "run.pause",
            Self::Resume { .. } => "run.resume",
            Self::Stop { .. } => "run.stop",
            Self::RevokeDiagnostics { .. } => "run.diagnostics.revoke",
            Self::RevokeUiValue { .. } => "run.ui_value.revoke",
            Self::RevokeSceneAnimator { .. } => "run.scene_animator.revoke",
            Self::RevokePublicNumber { .. } => "run.public_number.revoke",
            Self::Observe { .. } => "run.observe",
            Self::UiObserve { .. } => "run.ui.observe",
            Self::UiPerform { .. } => "run.ui.perform",
            Self::Interfaces { .. } => "run.interfaces",
        }
    }
    pub fn is_read_only(&self) -> bool {
        matches!(
            self,
            Self::Observe { .. } | Self::UiObserve { .. } | Self::Interfaces { .. }
        )
    }
    pub fn run(&self) -> Option<blueprint::RunId> {
        match self {
            Self::HeadlessGraphTrial { .. } => None,
            Self::Debug { control } => Some(control.run()),
            Self::CancelStart { .. } | Self::Start { .. } | Self::TestUi { .. } => None,
            Self::Pause { run }
            | Self::Resume { run }
            | Self::Stop { run }
            | Self::RevokeDiagnostics { run, .. }
            | Self::RevokeUiValue { run, .. }
            | Self::RevokeSceneAnimator { run, .. }
            | Self::RevokePublicNumber { run, .. } => Some(*run),
            Self::Observe { run } => *run,
            Self::UiObserve { owner } | Self::UiPerform { owner, .. } => Some(owner.run),
            Self::Interfaces { instance } => Some(instance.owner.run),
        }
    }
    pub fn validate(&self) -> Result<(), BridgeError> {
        if let Self::Debug { control } = self {
            return control.validate();
        }
        let invalid_generation = match self {
            Self::RevokeDiagnostics {
                expected_grant_generation,
                ..
            }
            | Self::RevokeUiValue {
                expected_grant_generation,
                ..
            }
            | Self::RevokePublicNumber {
                expected_grant_generation,
                ..
            }
            | Self::RevokeSceneAnimator {
                expected_grant_generation,
                ..
            } => *expected_grant_generation == 0,
            Self::UiObserve { owner } => owner.generation == 0,
            Self::UiPerform { owner, target, .. } => {
                owner.generation == 0 || target.owner.generation == 0 || target.generation == 0
            }
            Self::Interfaces { instance } => {
                instance.owner.generation == 0 || instance.generation == 0
            }
            _ => false,
        };
        if invalid_generation {
            return Err(BridgeError::new(
                "invalid_handle",
                "runtime handle generation must be positive",
            ));
        }

        if matches!(self, Self::CancelStart { sequence: 0 }) {
            return Err(BridgeError::new(
                "invalid_request",
                "preparation sequence must be positive",
            ));
        }

        if let Self::UiPerform {
            owner,
            expected_generation,
            target,
            action,
        } = self
        {
            if owner != &target.owner {
                return Err(BridgeError::new(
                    "invalid_handle",
                    "target owner differs from the exact requested owner",
                ));
            }
            if expected_generation.is_empty() || expected_generation.len() > 1024 {
                return Err(BridgeError::new(
                    "invalid_request",
                    "observation generation must contain 1..1024 bytes",
                ));
            }
            action.validate()?;
        }
        Ok(())
    }
}
/// Trusted Host metadata for authorization preflight; never returned as author content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeAccess {
    pub run: blueprint::RunId,
    pub assets: Vec<db::AssetId>,
}

/// Shared CLI/MCP decoder. Baselines and identities are never filled from current Host state.
pub fn tool_request(name: &str, args: serde_json::Value) -> Result<super::Request, BridgeError> {
    if !super::runtime_schema::inputs()
        .iter()
        .any(|(tool, ..)| *tool == name)
    {
        return Err(BridgeError::unsupported("unknown runtime tool"));
    }
    if name.starts_with("run.debug.") {
        let mut object = args.as_object().cloned().ok_or_else(|| {
            BridgeError::new("invalid_request", "debug arguments must be an object")
        })?;
        if object.contains_key("action") {
            return Err(BridgeError::new(
                "invalid_request",
                "debug action is selected by the declared tool",
            ));
        }
        object.insert(
            "action".into(),
            serde_json::json!(name.strip_prefix("run.debug.").unwrap()),
        );
        let control: super::DebugIntent = serde_json::from_value(serde_json::Value::Object(object))
            .map_err(|_| {
                BridgeError::new(
                    "invalid_request",
                    "debug arguments must match the strict declared schema",
                )
            })?;
        control.validate()?;
        return Ok(super::Request::Runtime {
            intent: RuntimeIntent::Debug { control },
        });
    }
    let mut object = args.as_object().cloned().ok_or_else(|| {
        BridgeError::new("invalid_request", "runtime arguments must be an object")
    })?;
    if object.contains_key("intent") {
        return Err(BridgeError::new(
            "invalid_request",
            "intent is selected by the declared tool",
        ));
    }
    object.insert(
        "intent".into(),
        serde_json::json!(name.strip_prefix("run.").unwrap().replace('.', "_")),
    );
    let intent: RuntimeIntent =
        serde_json::from_value(serde_json::Value::Object(object)).map_err(|_e| {
            BridgeError::new(
                "invalid_request",
                "runtime arguments do not match the declared strict schema",
            )
        })?;
    intent.validate()?;
    Ok(super::Request::Runtime { intent })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn exact_typed_handles_round_trip_and_reject_raw_uuid_or_foreign_owner() {
        let owner = RuntimeOwnerRef {
            run: SystemIdGenerator.generate(),
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        let target = RuntimeObjectRef {
            owner,
            kind: RuntimeObjectKind::UiWidget,
            object: SystemIdGenerator.generate(),
            generation: 1,
        };
        let intent = RuntimeIntent::UiPerform {
            owner,
            target,
            expected_generation: "opaque-instance:layout:focus".into(),
            action: RuntimeUiAction::SetText {
                value: "sensitive-test-only".into(),
            },
        };
        let mut wire = serde_json::to_value(&intent).unwrap();
        assert!(!format!("{intent:?}").contains("sensitive-test-only"));
        serde_json::from_value::<RuntimeIntent>(wire.clone())
            .unwrap()
            .validate()
            .unwrap();
        wire["target"]["object"] = serde_json::json!(target.object.as_raw().to_string());
        assert!(serde_json::from_value::<RuntimeIntent>(wire).is_err());
        let mut bad = target;
        bad.owner.generation += 1;
        assert!(
            RuntimeIntent::UiPerform {
                owner,
                target: bad,
                expected_generation: "lease".into(),
                action: RuntimeUiAction::Activate
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn no_private_variable_or_arbitrary_host_rpc_is_public() {
        for tag in ["variables", "set_variable", "host_call", "ui_set_text"] {
            assert!(
                serde_json::from_value::<RuntimeIntent>(serde_json::json!({"intent":tag})).is_err()
            );
        }
    }
    #[test]
    fn pointer_drag_and_wheel_actions_validate_and_round_trip() {
        let drag: RuntimeUiAction = serde_json::from_value(serde_json::json!({
            "action": "pointer_drag",
            "from": [10.0, 20.0],
            "to": [120.0, 40.0],
            "button": "primary",
            "steps": 6
        }))
        .unwrap();
        drag.validate().unwrap();
        let drag_wire = serde_json::to_value(&drag).unwrap();
        assert_eq!(drag_wire["action"], "pointer_drag");
        assert_eq!(drag_wire["steps"], 6);

        let wheel: RuntimeUiAction = serde_json::from_value(serde_json::json!({
            "action": "pointer_wheel",
            "delta": [0.0, -120.0]
        }))
        .unwrap();
        wheel.validate().unwrap();
        assert_eq!(serde_json::to_value(&wheel).unwrap()["action"], "pointer_wheel");

        // Invalid step counts and non-finite coordinates are rejected.
        let bad_steps = RuntimeUiAction::PointerDrag {
            from: [0.0, 0.0],
            to: [1.0, 1.0],
            button: RuntimePointerButton::Primary,
            steps: 0,
        };
        assert!(bad_steps.validate().is_err());
        let too_many_steps = RuntimeUiAction::PointerDrag {
            from: [0.0, 0.0],
            to: [1.0, 1.0],
            button: RuntimePointerButton::Primary,
            steps: 33,
        };
        assert!(too_many_steps.validate().is_err());
        let bad_wheel = RuntimeUiAction::PointerWheel {
            position: Some([f32::NAN, 0.0]),
            delta: [0.0, 1.0],
        };
        assert!(bad_wheel.validate().is_err());
    }

    #[test]
    fn animator_revocation_retains_exact_run_generation_and_closed_access_selection() {
        let run = SystemIdGenerator.generate::<blueprint::RunId>();
        for access in ["read", "seek"] {
            let request = tool_request(
                "run.scene_animator.revoke",
                serde_json::json!({
                    "run":run,"expected_grant_generation":3,"access":access,
                }),
            )
            .unwrap();
            let super::super::Request::Runtime { intent } = request else {
                panic!("runtime request required")
            };
            assert_eq!(intent.run(), Some(run));
            assert_eq!(intent.operation(), "run.scene_animator.revoke");
            assert!(!intent.is_read_only());
            let wire = serde_json::to_value(intent).unwrap();
            assert_eq!(wire["expected_grant_generation"], 3);
            assert_eq!(wire["access"], access);
        }
        for arguments in [
            serde_json::json!({"run":run,"expected_grant_generation":0,"access":"read"}),
            serde_json::json!({"run":run,"expected_grant_generation":3,"access":"write"}),
            serde_json::json!({"run":run,"expected_grant_generation":3,"access":"all"}),
            serde_json::json!({"run":run,"expected_grant_generation":3}),
            serde_json::json!({"expected_grant_generation":3,"access":"read"}),
        ] {
            assert!(tool_request("run.scene_animator.revoke", arguments).is_err());
        }
    }
}

/// Headless-only neutral trial identity. It contains no author graph body.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct HeadlessTrialSelection {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub project_revision: cell_project::ProjectRevision,
    pub document_revision: u64,
    pub definition: blueprint_editor::DefinitionId,
    pub graph: blueprint_editor::GraphId,
    pub selected: Option<blueprint_editor::NodeId>,
}
impl From<HeadlessTrialSelection> for cell_publish::compile::TrialSelection {
    fn from(v: HeadlessTrialSelection) -> Self {
        Self {
            project: v.project,
            asset: v.asset,
            project_revision: v.project_revision,
            document_revision: v.document_revision,
            definition: v.definition,
            graph: v.graph,
            selected: v.selected,
        }
    }
}
impl<'de> Deserialize<'de> for HeadlessTrialSelection {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TrialVisitor;
        impl<'de> serde::de::Visitor<'de> for TrialVisitor {
            type Value = HeadlessTrialSelection;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an exact neutral trial object with seven required fields")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Self::Value, M::Error> {
                let (
                    mut project,
                    mut asset,
                    mut project_revision,
                    mut document_revision,
                    mut definition,
                    mut graph,
                    mut selected,
                ) = (None, None, None, None, None, None, None);
                while let Some(field) = map.next_key::<String>()? {
                    macro_rules! read {
                        ($slot:ident) => {{
                            if $slot.is_some() {
                                return Err(serde::de::Error::duplicate_field(stringify!($slot)));
                            }
                            $slot = Some(map.next_value()?);
                        }};
                    }
                    match field.as_str() {
                        "project" => read!(project),
                        "asset" => read!(asset),
                        "project_revision" => read!(project_revision),
                        "document_revision" => read!(document_revision),
                        "definition" => read!(definition),
                        "graph" => read!(graph),
                        "selected" => read!(selected),
                        _ => {
                            return Err(serde::de::Error::unknown_field(
                                &field,
                                &[
                                    "project",
                                    "asset",
                                    "project_revision",
                                    "document_revision",
                                    "definition",
                                    "graph",
                                    "selected",
                                ],
                            ));
                        }
                    }
                }
                Ok(HeadlessTrialSelection {
                    project: project.ok_or_else(|| serde::de::Error::missing_field("project"))?,
                    asset: asset.ok_or_else(|| serde::de::Error::missing_field("asset"))?,
                    project_revision: project_revision
                        .ok_or_else(|| serde::de::Error::missing_field("project_revision"))?,
                    document_revision: document_revision
                        .ok_or_else(|| serde::de::Error::missing_field("document_revision"))?,
                    definition: definition
                        .ok_or_else(|| serde::de::Error::missing_field("definition"))?,
                    graph: graph.ok_or_else(|| serde::de::Error::missing_field("graph"))?,
                    selected: selected
                        .ok_or_else(|| serde::de::Error::missing_field("selected"))?,
                })
            }
        }
        deserializer.deserialize_map(TrialVisitor)
    }
}

#[cfg(test)]
mod headless_trial_codec_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use serde_json::json;
    fn selection() -> HeadlessTrialSelection {
        let mut ids = cell_id::SystemIdGenerator;
        HeadlessTrialSelection {
            project: ids.generate(),
            asset: ids.generate(),
            project_revision: cell_project::ProjectRevision::new(3),
            document_revision: 5,
            definition: ids.generate(),
            graph: ids.generate(),
            selected: None,
        }
    }
    fn envelope(selection: serde_json::Value) -> serde_json::Value {
        json!({"schema_id":super::super::protocol::REQUEST_SCHEMA_ID,"version":super::super::protocol::PROTOCOL_VERSION,
            "instance":uuid::Uuid::new_v4().to_string(),"request_id":uuid::Uuid::new_v4().to_string(),"grant":"test",
            "request":{"method":"checked","expected_context":{"host_startup":uuid::Uuid::new_v4().to_string(),"session_generation":1,"project":selection["project"],"published_revision":3,"author_cursor":null},
                "request":{"method":"headless_graph_trial","selection":selection}}})
    }
    #[test]
    fn native_trial_requires_exact_neutral_seven_field_object_and_required_nullable_selection() {
        let value = envelope(json!(selection()));
        let decode = |value: &serde_json::Value| {
            super::super::editor_ui_protocol::decode_envelope(&serde_json::to_vec(value).unwrap())
        };
        assert!(decode(&value).is_ok());
        let mut missing = value.clone();
        missing["request"]["request"]["selection"]
            .as_object_mut()
            .unwrap()
            .remove("selected");
        assert!(decode(&missing).is_err());
        let mut sequence = value.clone();
        sequence["request"]["request"]["selection"] = json!([]);
        assert!(decode(&sequence).is_err());
        let mut unknown = value.clone();
        unknown["request"]["request"]["selection"]["body"] = json!({});
        assert!(decode(&unknown).is_err());
        let wire = serde_json::to_string(&value)
            .unwrap()
            .replace("\"selected\":null", "\"selected\":null,\"selected\":null");
        assert!(super::super::editor_ui_protocol::decode_envelope(wire.as_bytes()).is_err());
        let mut wrong = value;
        wrong["request"]["request"]["selection"]["definition"] =
            wrong["request"]["request"]["selection"]["asset"].clone();
        assert!(decode(&wrong).is_err());
    }
    #[test]
    fn internal_trial_can_be_serialized_but_native_runtime_cannot_deserialize_it_or_advertise_gui_tool()
     {
        let selection = selection();
        let internal = RuntimeIntent::HeadlessGraphTrial { selection };
        let encoded = serde_json::to_value(internal).unwrap();
        assert!(serde_json::from_value::<RuntimeIntent>(encoded.clone()).is_err());
        let mut value = envelope(json!(selection));
        value["request"] = json!({"method":"runtime","intent":encoded});
        assert!(
            super::super::editor_ui_protocol::decode_envelope(&serde_json::to_vec(&value).unwrap())
                .is_err()
        );
        assert!(
            !super::super::runtime_schema::inputs()
                .iter()
                .any(|(name, ..)| name.contains("graph_trial"))
        );
    }
}
