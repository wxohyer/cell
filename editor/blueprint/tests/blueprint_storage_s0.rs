//! Opt-in S0 Native baseline. Real Reference Provider, real Blueprint adapter and
//! public Session Commands. No synthetic adapter, budget override, or history reset.
//! All timings are headless API boundaries, NEVER GUI confirmation/present timings.
//! Set CELL_S0_ROOT to an absolute task-owned directory for portable/CI runs.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const DEFAULT_ROOT: &str =
    "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-enabled-20261101/qa/s0";
const PROFILE: &str = "qa.blueprint-storage-s0.v1";
const LIMIT: usize = 32 << 20;
// Production Reference history's documented entry bound, independent of the observed stack.
const RETAINED_HISTORY_LIMIT: u64 = 1_000;
const TEMPLATES: [NodeTemplate; 7] = [
    NodeTemplate::Float,
    NodeTemplate::Integer,
    NodeTemplate::Boolean,
    NodeTemplate::Text,
    NodeTemplate::String,
    NodeTemplate::FormatText,
    NodeTemplate::PrintString,
];
const GROUPS: [&str; 12] = [
    "title",
    "scalar",
    "enabled",
    "print",
    "move",
    "connect",
    "disconnect",
    "pin_grow",
    "pin_shrink",
    "node_create",
    "node_delete",
    "batch_move",
];
const KINDS: [&str; 7] = [
    "blueprint.data.float",
    "blueprint.data.integer",
    "blueprint.data.boolean",
    "blueprint.data.text",
    "blueprint.data.string",
    "blueprint.text.format",
    "blueprint.output.print_string",
];
type RunResult<T> = Result<T, String>;

fn task_root() -> RunResult<PathBuf> {
    let root = std::env::var_os("CELL_S0_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_ROOT));
    if !root.is_absolute() {
        return Err("CELL_S0_ROOT must be a nonempty absolute task directory".into());
    }
    Ok(root)
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}
fn write_new_bytes(path: &Path, bytes: &[u8]) -> RunResult<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(err)?;
    file.write_all(bytes).map_err(err)
}
fn write_new_json(path: &Path, value: &Value) -> RunResult<()> {
    write_new_bytes(path, &serde_json::to_vec_pretty(value).map_err(err)?)
}
fn log(dir: &Path, value: Value) {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("events.jsonl"))
        .unwrap();
    writeln!(file, "{value}").unwrap();
    file.flush().unwrap();
    println!("S0 {value}");
}
fn err(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}
fn elapsed(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

struct Counters {
    codec: Arc<BlueprintCodecWorkCapture>,
    definition: Arc<DefinitionWorkCapture>,
}
impl Counters {
    fn start() -> Self {
        Self {
            codec: BlueprintCodecWorkCapture::start(),
            definition: DefinitionWorkCapture::start(),
        }
    }
    fn snapshot(&self) -> Value {
        json!({"codec":self.codec.snapshot(),"definition":self.definition.snapshot()})
    }
}
impl Drop for Counters {
    fn drop(&mut self) {
        self.codec.stop();
        self.definition.stop();
    }
}
struct OwnedChild(std::process::Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[derive(Clone, Copy)]
enum ColdPhase {
    Initial,
    History,
    Redo,
    Final,
}

fn cold_process(dir: &Path, phase: ColdPhase) -> RunResult<u32> {
    let root = task_root()?.canonicalize().map_err(err)?;
    let dir = dir.canonicalize().map_err(err)?;
    if !dir.starts_with(&root) {
        return Err("cold child may only open task-owned evidence".into());
    }
    let (test, stem, phase, exit_stage, timeout_stage) = match phase {
        ColdPhase::Initial => (
            "s0_cold_child",
            "cold",
            "initial",
            "cold_child_exit",
            "cold_child_timeout",
        ),
        ColdPhase::History => (
            "s0_cold_reopen_history_child",
            "cold-history",
            "history",
            "cold_history_child_exit",
            "cold_history_child_timeout",
        ),
        ColdPhase::Redo => (
            "s0_cold_redo_child",
            "cold-redo",
            "redo",
            "cold_redo_child_exit",
            "cold_redo_child_timeout",
        ),
        ColdPhase::Final => (
            "s0_cold_final_reopen_child",
            "cold-final",
            "final",
            "cold_final_child_exit",
            "cold_final_child_timeout",
        ),
    };
    let timeout_seconds = match std::env::var("CELL_S0_COLD_CHILD_TIMEOUT_SECONDS") {
        Ok(value) => value.parse::<u64>().map_err(err)?,
        Err(std::env::VarError::NotPresent) => 120,
        Err(error) => return Err(err(error)),
    };
    if timeout_seconds == 0 {
        return Err("cold child timeout must be positive".into());
    }
    let mut child = OwnedChild(
        std::process::Command::new(std::env::current_exe().map_err(err)?)
            .args(["--ignored", "--exact", test, "--nocapture"])
            .env("CELL_S0_ROOT", root)
            .env("CELL_S0_COLD_DIR", &dir)
            .stdout(fs::File::create(dir.join(format!("{stem}.stdout.log"))).map_err(err)?)
            .stderr(fs::File::create(dir.join(format!("{stem}.stderr.log"))).map_err(err)?)
            .spawn()
            .map_err(err)?,
    );
    let start = Instant::now();
    loop {
        if let Some(status) = child.0.try_wait().map_err(err)? {
            log(
                &dir,
                json!({"stage":exit_stage,"phase":phase,"pid":child.0.id(),"status":status.to_string(),
                    "exit_code":status.code(),"success":status.success(),"wall_ms":elapsed(start),"timeout_seconds":timeout_seconds}),
            );
            return if status.success() {
                Ok(child.0.id())
            } else {
                Err(format!("independent {phase} cold child failed: {status}"))
            };
        }
        if start.elapsed() > Duration::from_secs(timeout_seconds) {
            let pid = child.0.id();
            child.0.kill().map_err(err)?;
            let status = child.0.wait().map_err(err)?;
            log(
                &dir,
                json!({"stage":timeout_stage,"phase":phase,"pid":pid,"timeout_seconds":timeout_seconds,"status":status.to_string(),
                    "exit_code":status.code(),"success":status.success()}),
            );
            return Err(format!(
                "independent {phase} cold child exceeded {timeout_seconds} seconds; killed only owned child"
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn specs() -> Vec<ProjectTemplateAsset> {
    vec![ProjectTemplateAsset {
        kind: db::AssetKind::Blueprint,
        path: db::AssetPath::new("Graphs/S0.bp").unwrap(),
        display_name: "S0 real Blueprint".into(),
    }]
}

// Diagnostic seed only: the trusted template uses the current owning codec and
// the REAL adapter. It does not claim successful per-node Command construction,
// nor emulate that construction's retained history or accumulated result quota.
struct SeededTemplate {
    nodes: usize,
}
impl ProjectCreationTemplate for SeededTemplate {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        specs()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(BlueprintProjectAdapter::new())]
    }
    fn create_document(
        &self,
        index: usize,
        asset: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if index != 0 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "S0 seed supports exactly one asset",
            ));
        }
        let adapter = BlueprintProjectAdapter::new();
        let mut doc = decode_program(&adapter.create_document(asset)?)?;
        let graph_id = doc.main_graph;
        let graph = &mut doc
            .attachment
            .inline_definition_mut()
            .unwrap()
            .graphs
            .iter_mut()
            .find(|g| g.id == graph_id)
            .unwrap()
            .data;
        let initial = graph.nodes.len();
        if self.nodes < initial {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "S0 seed cannot remove the initial ready node",
            ));
        }
        let ids = NamespacedIdGenerator::new(*asset.as_raw());
        for index in initial..self.nodes {
            let id: NodeId = ids.derive(format!("s0-seed/nodes/{index}"));
            let node = NodeData::new(id, TEMPLATES[(index - initial) % TEMPLATES.len()]);
            graph.presentation.nodes.insert(
                id,
                NodePresentation::for_node(
                    &node,
                    [(index % 25) as f32 * 240., (index / 25) as f32 * 180.],
                ),
            );
            graph.nodes.push(node);
        }
        let bytes = encode_program(&doc)?;
        adapter.validate_document(&bytes)?;
        Ok(bytes)
    }
}
fn provider(dir: &Path) -> RunResult<ProjectStoreProviderHandle> {
    let p: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(dir.join("user-state")),
    );
    p.register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .map_err(err)?;
    let recipe: Value =
        serde_json::from_slice(&fs::read(dir.join("recipe.json")).map_err(err)?).map_err(err)?;
    let template: Arc<dyn ProjectCreationTemplate> = if recipe["construction_mode"] == "seeded" {
        Arc::new(SeededTemplate {
            nodes: recipe["requested_nodes"]
                .as_u64()
                .ok_or("missing seeded node count")? as usize,
        })
    } else {
        Arc::new(BlueprintCreationTemplate::new(PROFILE, specs()).map_err(err)?)
    };
    p.register_creation_template(template).map_err(err)?;
    Ok(p)
}
async fn read(s: &ProjectSessionHandle, a: db::AssetId) -> RunResult<(Vec<u8>, u64)> {
    let body = s
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: s.manifest().project_id,
                asset: a,
                expected_project_revision: s.current_project_revision().map_err(err)?,
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .map_err(err)?;
    Ok((
        body.document
            .bytes
            .materialize(LIMIT)
            .map_err(err)?
            .to_vec(),
        body.document.revision,
    ))
}
async fn saved(s: &ProjectSessionHandle, a: db::AssetId) -> RunResult<Vec<u8>> {
    let revision = s.current_catalog().map_err(err)?.assets[&a]
        .current_revision
        .ok_or("missing Saved revision")?;
    Ok(s.read_saved_author_document(
        ProjectSavedAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset: a,
            revision,
            expected_project_revision: s.current_project_revision().map_err(err)?,
            max_bytes: LIMIT as u64,
        },
        OperationContext::default(),
    )
    .await
    .map_err(err)?
    .bytes)
}

fn saved_revision(s: &ProjectSessionHandle, a: db::AssetId) -> RunResult<Value> {
    let catalog = s.current_catalog().map_err(err)?;
    let revision = catalog
        .assets
        .get(&a)
        .ok_or("missing Saved owner")?
        .current_revision
        .ok_or("missing Saved revision")?;
    serde_json::to_value(revision).map_err(err)
}

// These immutable QA oracles are captured from the accepted author state, after
// the independent effect check and before any later Save or cold read. Follow-up
// processes never replace them with a value obtained from the product under test.
async fn retain_history_state(
    dir: &Path,
    s: &ProjectSessionHandle,
    a: db::AssetId,
    state_index: usize,
    group: &str,
) -> RunResult<Value> {
    let (bytes, revision) = read(s, a).await?;
    let file = format!("expected-history-{state_index:05}.bp");
    write_new_bytes(&dir.join(&file), &bytes)?;
    Ok(
        json!({"state_index":state_index,"group":group,"author_file":file,
        "digest":db::BlobId::for_bytes(&bytes),"author_revision":revision,
        "origin_cursor":s.edit_cursor().map_err(err)?,
        "origin_history_counts":s.history_state().map_err(err)?}),
    )
}

fn expected_bytes(dir: &Path, file: &Value, digest: &Value) -> RunResult<Vec<u8>> {
    let file = file.as_str().ok_or("missing expected body filename")?;
    if Path::new(file).file_name().and_then(|name| name.to_str()) != Some(file) {
        return Err("expected body must be one task-owned filename".into());
    }
    let bytes = fs::read(dir.join(file)).map_err(err)?;
    if serde_json::to_value(db::BlobId::for_bytes(&bytes)).map_err(err)? != *digest {
        return Err(format!("immutable expected body digest mismatch: {file}"));
    }
    Ok(bytes)
}

fn history_counts(undo: usize, redo: usize) -> Value {
    json!({"undo_len":undo,"redo_len":redo,"can_undo":undo!=0,"can_redo":redo!=0})
}

fn history_states_for_request(dir: &Path, request: &Value) -> RunResult<Vec<Value>> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.join("history-states.json")).map_err(err)?)
            .map_err(err)?;
    if manifest["asset"] != request["asset"] {
        return Err("history oracle owner differs from cold request".into());
    }
    let mut states = manifest["states"]
        .as_array()
        .ok_or("missing parent history states")?
        .clone();
    let edits = manifest["edits"]
        .as_u64()
        .ok_or("missing history edit count")?;
    let workload_steps = edits.checked_add(1).ok_or("history step count overflow")?;
    if states.len() as u64 != workload_steps {
        return Err(
            "history oracle does not cover the complete workload and exact retained window".into(),
        );
    }
    states.push(request["continuation_state"].clone());
    let mut previous_count = None;
    for (index, state) in states.iter().enumerate() {
        if state["state_index"] != json!(index) {
            return Err("history oracle state indices are not contiguous".into());
        }
        let counts = &state["origin_history_counts"];
        let undo = counts["undo_len"]
            .as_u64()
            .ok_or("missing frozen Undo count")?;
        if undo > RETAINED_HISTORY_LIMIT || counts["redo_len"] != json!(0) {
            return Err("history oracle contains an invalid frozen stack".into());
        }
        if previous_count.is_some_and(|previous| undo == 0 || undo > previous + 1) {
            return Err("history oracle append did not preserve a legal retained window".into());
        }
        previous_count = Some(undo);
    }
    let steps = workload_steps.min(previous_count.ok_or("missing continuation state")?);
    if request["undo_steps"] != json!(steps)
        || request["redo_steps"] != json!(steps)
        || states.last().map(|state| &state["origin_history_counts"])
            != Some(&request["roundtrip_start"]["history_counts"])
    {
        return Err("history request differs from the exact frozen retained window".into());
    }
    let evicted = usize::try_from(workload_steps - steps).map_err(err)?;
    Ok(states.split_off(evicted))
}

fn target(doc: &BlueprintProgramDocument) -> GraphTarget {
    GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    }
}
fn args(values: Vec<(&str, SemanticValue)>) -> BTreeMap<SemanticName, SemanticValue> {
    values
        .into_iter()
        .map(|(k, v)| (k.parse().unwrap(), v))
        .collect()
}
fn command(
    a: db::AssetId,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
    revision: u64,
) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset: a,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments,
            expected_revision: Some(revision),
            dry_run: false,
        },
    }
}
fn property(
    a: db::AssetId,
    g: GraphTarget,
    node: NodeId,
    name: &str,
    value: SemanticValue,
    revision: u64,
) -> ProjectCommand {
    command(
        a,
        node_semantic_ref(a.into_raw(), g, node),
        "blueprint.property_set",
        args(vec![
            ("blueprint.property_name", SemanticValue::Text(name.into())),
            ("blueprint.property_value", value),
        ]),
        revision,
    )
}
fn create(
    a: db::AssetId,
    g: GraphTarget,
    kind: &str,
    index: usize,
    revision: u64,
) -> ProjectCommand {
    command(
        a,
        graph_semantic_ref(a.into_raw(), g),
        "blueprint.node_create",
        args(vec![
            ("blueprint.node_kind", SemanticValue::Text(kind.into())),
            (
                "blueprint.position_x",
                SemanticValue::Number((index % 25) as f64 * 240.),
            ),
            (
                "blueprint.position_y",
                SemanticValue::Number((index / 25) as f64 * 180.),
            ),
        ]),
        revision,
    )
}

// Metadata scans happen outside accept/flush timing. These are observed final
// file changes, not storage-write-call counts. CAS object identity is its path.
fn inventory(root: &Path) -> BTreeMap<PathBuf, u64> {
    fn walk(root: &Path, p: &Path, out: &mut BTreeMap<PathBuf, u64>) {
        for entry in fs::read_dir(p).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                walk(root, &path, out);
            } else if meta.is_file() {
                out.insert(path.strip_prefix(root).unwrap().to_path_buf(), meta.len());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}
fn io_delta(root: &Path, before: &BTreeMap<PathBuf, u64>, after: &BTreeMap<PathBuf, u64>) -> Value {
    let mut roles: BTreeMap<String, Value> = BTreeMap::new();
    let mut files = Vec::new();
    let mut bytes = 0;
    let mut cas_bytes = 0;
    let mut cas_count = 0;
    for (path, len) in after.iter().filter(|(p, _)| !before.contains_key(*p)) {
        bytes += len;
        let cas = path.components().any(|p| p.as_os_str() == "objects");
        if cas {
            cas_bytes += len;
            cas_count += 1;
        }
        let value: Option<Value> = fs::read(root.join(path))
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok());
        let role = value
            .as_ref()
            .and_then(|v| v.get("role"))
            .and_then(Value::as_str)
            .unwrap_or("unclassified")
            .to_string();
        let payload_bytes = value
            .as_ref()
            .and_then(|v| v.get("payload"))
            .map(|v| serde_json::to_vec(v).unwrap().len())
            .unwrap_or(0);
        let entry = roles
            .entry(role.clone())
            .or_insert(json!({"new_files":0,"envelope_bytes":0,"payload_reencoded_bytes":0}));
        for (key, add) in [
            ("new_files", 1),
            ("envelope_bytes", *len),
            ("payload_reencoded_bytes", payload_bytes as u64),
        ] {
            entry[key] = json!(entry[key].as_u64().unwrap() + add);
        }
        let text = value.as_ref().map(Value::to_string).unwrap_or_default();
        files.push(json!({"path":path,"bytes":len,"cas":cas,"role":role,
            "contains_graph_record":text.contains("graph_record"),"contains_attachment_record":text.contains("attachment_record")}));
    }
    json!({"new_files":files,"new_file_bytes":bytes,"new_cas_bytes":cas_bytes,"new_cas_objects":cas_count,"roles":roles,
        "logical_bytes_before":before.values().sum::<u64>(),"logical_bytes_after":after.values().sum::<u64>(),
        "size_changed_existing_paths":after.iter().filter(|(p,n)|before.get(*p).is_some_and(|old|old!=*n)).map(|(p,_)|p).collect::<Vec<_>>(),
        "physical_allocated_bytes":Value::Null,"write_calls":Value::Null})
}
// Independent small effect checks do not invoke the production reducer. They
// validate the requested field/topology outcome; they are not a full Diff oracle.
fn verify_effect(before: &[u8], after: &[u8], cmd: &ProjectCommand) -> RunResult<Value> {
    let old = decode_program(before).map_err(err)?;
    let new = decode_program(after).map_err(err)?;
    let before_definition = old.attachment.inline_definition().unwrap();
    let after_definition = new.attachment.inline_definition().unwrap();
    if old.main_graph != new.main_graph || before_definition.id != after_definition.id {
        return Err("owning Definition/Graph identity changed".into());
    }
    let old = before_definition.graph(old.main_graph).unwrap();
    let new = after_definition.graph(new.main_graph).unwrap();
    let ProjectCommand::ApplySemanticAction { request, .. } = cmd else {
        return Err("oracle needs semantic action".into());
    };
    let arg = |name: &str| {
        request
            .arguments
            .get(&name.parse::<SemanticName>().unwrap())
            .ok_or_else(|| format!("oracle missing {name}"))
    };
    let find = |id| {
        new.nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or_else(|| format!("oracle missing node {id}"))
    };
    let ensure = |ok: bool, message: &str| {
        if ok {
            Ok(())
        } else {
            Err(format!("effect mismatch: {message}"))
        }
    };
    match request.operation.as_str() {
        "blueprint.node_create" => {
            ensure(new.nodes.len() == old.nodes.len() + 1, "create node count")?;
            ensure(
                old.nodes.iter().all(|n| new.nodes.contains(n)),
                "create preserves existing nodes",
            )?;
            let added = new
                .nodes
                .iter()
                .find(|n| !old.nodes.iter().any(|o| o.id == n.id))
                .ok_or("create missing fresh identity")?;
            let SemanticValue::Text(kind) = arg("blueprint.node_kind")? else {
                return Err("create kind type".into());
            };
            let templates = [
                NodeTemplate::Float,
                NodeTemplate::Integer,
                NodeTemplate::Boolean,
                NodeTemplate::Text,
                NodeTemplate::String,
                NodeTemplate::FormatText,
                NodeTemplate::PrintString,
            ];
            let expected = KINDS
                .iter()
                .position(|k| *k == kind.as_str())
                .ok_or("oracle unknown template")?;
            ensure(
                added.template == templates[expected],
                "created node template",
            )?;
        }
        "blueprint.node_delete" => {
            let (_, _, id) = parse_node_target(&request.target).ok_or("delete identity")?;
            ensure(
                old.nodes.len() == new.nodes.len() + 1 && new.nodes.iter().all(|n| n.id != id),
                "delete exact target/count",
            )?;
            ensure(
                new.connections
                    .iter()
                    .all(|e| e.from_node != id && e.to_node != id),
                "delete associated edges",
            )?;
        }
        "blueprint.property_set" => {
            let (_, _, id) = parse_node_target(&request.target).ok_or("property identity")?;
            let node = find(id)?;
            let SemanticValue::Text(name) = arg("blueprint.property_name")? else {
                return Err("property name type".into());
            };
            let value = arg("blueprint.property_value")?;
            let matches = match (name.as_str(), value) {
                ("blueprint.title", SemanticValue::Text(v)) => node.title == *v,
                ("blueprint.enabled", SemanticValue::Bool(v)) => node.enabled == *v,
                ("blueprint.value", SemanticValue::Number(v)) => {
                    matches!(node.property,NodeProperty::Float(n) if n.to_bits()==v.to_bits())
                }
                ("blueprint.text", SemanticValue::Text(v)) => {
                    matches!(&node.property,NodeProperty::PrintString(p) if p.text==*v)
                }
                ("blueprint.arguments", SemanticValue::Integer(v)) => {
                    node.format_text_arguments as i64 == *v && node.pins.len() == *v as usize + 2
                }
                _ => return Err(format!("oracle unsupported property {name}")),
            };
            ensure(matches, "requested property value")?;
            ensure(old.nodes.len() == new.nodes.len(), "property node count")?;
        }
        "blueprint.node_move" => {
            let (_, _, id) = parse_node_target(&request.target).ok_or("move identity")?;
            let (SemanticValue::Number(x), SemanticValue::Number(y)) =
                (arg("blueprint.position_x")?, arg("blueprint.position_y")?)
            else {
                return Err("move coordinates".into());
            };
            ensure(
                new.presentation
                    .nodes
                    .get(&id)
                    .is_some_and(|p| p.position == [*x as f32, *y as f32]),
                "move position",
            )?;
            ensure(
                old.nodes == new.nodes && old.connections == new.connections,
                "move keeps logic",
            )?;
        }
        "blueprint.nodes_move" => {
            let (SemanticValue::List(nodes), SemanticValue::List(positions)) =
                (arg("blueprint.nodes")?, arg("blueprint.positions")?)
            else {
                return Err("batch move lists".into());
            };
            for (node, position) in nodes.iter().zip(positions) {
                let SemanticValue::Reference(node) = node else {
                    return Err("batch node reference".into());
                };
                let (_, _, id) = parse_node_target(node).ok_or("batch move identity")?;
                let SemanticValue::List(position) = position else {
                    return Err("batch coordinates".into());
                };
                let [SemanticValue::Number(x), SemanticValue::Number(y)] = position.as_slice()
                else {
                    return Err("batch coordinates arity".into());
                };
                ensure(
                    new.presentation
                        .nodes
                        .get(&id)
                        .is_some_and(|p| p.position == [*x as f32, *y as f32]),
                    "batch move position",
                )?;
            }
            ensure(
                old.nodes == new.nodes && old.connections == new.connections,
                "batch move keeps logic",
            )?;
        }
        "blueprint.pin_connect" => {
            let (_, _, from_node, from_pin) =
                parse_pin_target(&request.target).ok_or("source pin identity")?;
            let SemanticValue::Reference(to) = arg("blueprint.target_pin")? else {
                return Err("target pin reference".into());
            };
            let (_, _, to_node, to_pin) = parse_pin_target(to).ok_or("target pin identity")?;
            ensure(
                new.connections.iter().any(|e| {
                    e.from_node == from_node
                        && e.from_pin == from_pin
                        && e.to_node == to_node
                        && e.to_pin == to_pin
                }),
                "exact connected edge",
            )?;
            ensure(old.nodes == new.nodes, "connect preserves nodes")?;
        }
        "blueprint.pin_disconnect" => {
            let (_, _, node, pin) =
                parse_pin_target(&request.target).ok_or("disconnect pin identity")?;
            ensure(
                new.connections.iter().all(|e| {
                    !((e.from_node == node && e.from_pin == pin)
                        || (e.to_node == node && e.to_pin == pin))
                }),
                "disconnect target edges",
            )?;
            ensure(old.nodes == new.nodes, "disconnect preserves nodes")?;
        }
        op => return Err(format!("oracle unsupported {op}")),
    }
    Ok(
        json!({"operation":request.operation,"validated_requested_effect":true,"before_nodes":old.nodes.len(),"after_nodes":new.nodes.len(),"before_edges":old.connections.len(),"after_edges":new.connections.len()}),
    )
}

async fn measured(
    dir: &Path,
    s: &ProjectSessionHandle,
    a: db::AssetId,
    stage: &str,
    index: usize,
    cmd: ProjectCommand,
) -> RunResult<()> {
    let root = dir.join("project.cell");
    let before = inventory(&root);
    let cursor = s.edit_cursor().map_err(err)?;
    let cid = SystemIdGenerator.generate();
    log(
        dir,
        json!({"stage":"command_request","operation_group":stage,"index":index,"command_id":cid,"command":cmd,"expected_cursor":cursor}),
    );
    let (before_body, _) = read(s, a).await?;
    let frozen = cmd.clone();
    let counters = Counters::start();
    let started = Instant::now();
    let result = s
        .accept_session_edit(
            cid,
            cmd,
            format!("S0 {stage} {index}"),
            s.current_project_revision().map_err(err)?,
            cursor,
        )
        .await;
    let accept_ms = elapsed(started);
    let after_accept = counters.snapshot();
    let result = match result {
        Ok(v) => v,
        Err(e) => {
            log(
                dir,
                json!({"stage":stage,"index":index,"command_id":cid,"accept_ms":accept_ms,"error":err(&e),"before_cursor":cursor,"after_cursor":s.edit_cursor().map_err(err).ok(),"counters_after_accept":after_accept,"io":io_delta(&root,&before,&inventory(&root))}),
            );
            return Err(err(e));
        }
    };
    let accepted = result.status == ProjectSessionEditStatus::AcceptedInSession
        && result.to.seq == cursor.seq + 1;
    let projection = Instant::now();
    let visible = read(s, a).await;
    let author_read_ms = elapsed(projection);
    let after_author_read = counters.snapshot();
    let flush_start = Instant::now();
    let flush = s.flush_session_recovery().await;
    let flush_ms = elapsed(flush_start);
    let after_flush = counters.snapshot();
    drop(counters);
    let oracle = visible
        .as_ref()
        .map_err(|e| e.clone())
        .and_then(|(b, _)| verify_effect(&before_body, b, &frozen));
    let after = inventory(&root);
    let body_info = visible
        .as_ref()
        .ok()
        .map(|(b, r)| json!({"revision":r,"bytes":b.len(),"digest":db::BlobId::for_bytes(b)}));
    let diffs: Vec<_>=result.changes.iter().filter_map(|c|match c {ProjectChange::Semantic{diff,..}=>Some(json!({"bytes":serde_json::to_vec(diff).unwrap().len(),"changes":diff.changes.len()})),_=>None}).collect();
    log(
        dir,
        json!({"stage":stage,"index":index,"command_id":cid,"status":format!("{:?}",result.status),"from":result.from,"to":result.to,
        "accept_ms":accept_ms,"headless_author_read_ms":author_read_ms,"flush_ms":flush_ms,"flush":format!("{flush:?}"),"author":body_info,
        "effect_oracle":match &oracle {Ok(v)=>json!({"ok":true,"effect":v}),Err(e)=>json!({"ok":false,"error":e})},"counters_cumulative":{"after_accept":after_accept,"after_author_read":after_author_read,"after_flush":after_flush},
        "forward_receipt_diffs":diffs,"receipt_bytes":serde_json::to_vec(&result).unwrap().len(),"diagnostics":result.diagnostics,
        "io":io_delta(&root,&before,&after),"confirm_to_view_ms":Value::Null,"rss_peak_bytes":Value::Null}),
    );
    if !accepted {
        return Err(format!(
            "{stage} not accepted as exactly one edit: {:?}",
            result.status
        ));
    }
    visible?;
    oracle?;
    let durable = flush.map_err(err)?;
    if durable != result.to.seq {
        return Err(format!("flush seq {durable} != accepted {}", result.to.seq));
    }
    Ok(())
}
fn describe(bytes: &[u8]) -> RunResult<Value> {
    let doc = decode_program(bytes).map_err(err)?;
    let d = doc.attachment.inline_definition().unwrap();
    let g = d.graph(doc.main_graph).unwrap();
    let mut types = BTreeMap::<String, usize>::new();
    for n in &g.nodes {
        *types.entry(format!("{:?}", n.template)).or_default() += 1;
    }
    Ok(
        json!({"nodes":g.nodes.len(),"pins":g.nodes.iter().map(|n|n.pins.len()).sum::<usize>(),"edges":g.connections.len(),
        "routes":g.presentation.routes.len(),"canonical_bytes":bytes.len(),"canonical_digest":db::BlobId::for_bytes(bytes),"types":types,
        "definition":d.id,"graph":doc.main_graph,"layout":"25 columns; x=240*(index%25), y=180*(index/25)"}),
    )
}
async fn save(
    dir: &Path,
    s: &ProjectSessionHandle,
    label: &str,
) -> RunResult<ProjectCommandStatus> {
    let root = dir.join("project.cell");
    let before = inventory(&root);
    let before_cursor = s.edit_cursor().map_err(err)?;
    let before_revision = s.current_project_revision().map_err(err)?;
    let before_history = s.history_state().map_err(err)?;
    let dirty_before = s.has_unsaved_author_changes().map_err(err)?;
    let asset = s
        .current_catalog()
        .map_err(err)?
        .assets
        .values()
        .next()
        .ok_or("save fixture has no owner")?
        .id;
    let saved_before = saved(s, asset).await?;
    let counters = Counters::start();
    let start = Instant::now();
    let result = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            label.into(),
            s.current_project_revision().map_err(err)?,
            s.edit_cursor().map_err(err)?,
        )
        .await;
    let result = match result {
        Ok(p) => s.apply_prepared_session_save(p).await.map_err(err),
        Err(e) => Err(err(e)),
    };
    log(
        dir,
        json!({"stage":"save","label":label,"save_ms":elapsed(start),"dirty_before":dirty_before,"result":format!("{result:?}"),"counters":counters.snapshot(),"io":io_delta(&root,&before,&inventory(&root))}),
    );
    let r = result?;
    match r.command.status {
        ProjectCommandStatus::Applied => Ok(ProjectCommandStatus::Applied),
        ProjectCommandStatus::Validated if !dirty_before => {
            if s.edit_cursor().map_err(err)? != before_cursor
                || s.current_project_revision().map_err(err)? != before_revision
                || s.history_state().map_err(err)? != before_history
                || saved(s, asset).await? != saved_before
            {
                return Err("clean Save Validated changed cursor/revision/history/Saved".into());
            }
            log(
                dir,
                json!({"stage":"save_noop_validated","label":label,"cursor":before_cursor,"saved_digest":db::BlobId::for_bytes(&saved_before),"unchanged_cursor_revision_history_saved":true}),
            );
            Ok(ProjectCommandStatus::Validated)
        }
        status => Err(format!(
            "save status {status:?}; dirty_before={dirty_before}"
        )),
    }
}

async fn sequence_command(
    s: &ProjectSessionHandle,
    a: db::AssetId,
    index: usize,
    temporary: &mut Option<NodeId>,
) -> RunResult<ProjectCommand> {
    let (bytes, revision) = read(s, a).await?;
    let doc = decode_program(&bytes).map_err(err)?;
    let g = target(&doc);
    let graph = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap();
    let node = |t| {
        graph
            .nodes
            .iter()
            .find(|n| n.template == t)
            .ok_or_else(|| format!("fixture missing {t:?}"))
    };
    let float = node(NodeTemplate::Float)?;
    let string = node(NodeTemplate::String)?;
    let format = node(NodeTemplate::FormatText)?;
    let print = node(NodeTemplate::PrintString)?;
    let turn = (index / GROUPS.len()) as f64;
    Ok(match index % GROUPS.len() {
        0 => property(
            a,
            g,
            float.id,
            "blueprint.title",
            SemanticValue::Text(format!("S0 title {index}")),
            revision,
        ),
        1 => property(
            a,
            g,
            float.id,
            "blueprint.value",
            SemanticValue::Number(10.25 + turn),
            revision,
        ),
        2 => property(
            a,
            g,
            float.id,
            "blueprint.enabled",
            SemanticValue::Bool(!float.enabled),
            revision,
        ),
        3 => property(
            a,
            g,
            print.id,
            "blueprint.text",
            SemanticValue::Text(format!("S0 Print {index}")),
            revision,
        ),
        4 => command(
            a,
            node_semantic_ref(a.into_raw(), g, float.id),
            "blueprint.node_move",
            args(vec![
                ("blueprint.position_x", SemanticValue::Number(50. + turn)),
                ("blueprint.position_y", SemanticValue::Number(75. + turn)),
            ]),
            revision,
        ),
        5 => command(
            a,
            pin_semantic_ref(a.into_raw(), g, string.id, string.pins[0]),
            "blueprint.pin_connect",
            args(vec![(
                "blueprint.target_pin",
                SemanticValue::Reference(Box::new(pin_semantic_ref(
                    a.into_raw(),
                    g,
                    format.id,
                    format.pins[0],
                ))),
            )]),
            revision,
        ),
        6 => command(
            a,
            pin_semantic_ref(a.into_raw(), g, format.id, format.pins[0]),
            "blueprint.pin_disconnect",
            BTreeMap::new(),
            revision,
        ),
        7 => property(
            a,
            g,
            format.id,
            "blueprint.arguments",
            SemanticValue::Integer(2),
            revision,
        ),
        8 => property(
            a,
            g,
            format.id,
            "blueprint.arguments",
            SemanticValue::Integer(1),
            revision,
        ),
        9 => {
            *temporary = Some(graph.nodes.last().unwrap().id);
            create(a, g, "blueprint.data.float", graph.nodes.len(), revision)
        }
        10 => {
            let old = temporary.take().ok_or("missing create pairing")?;
            let created = graph.nodes.last().unwrap().id;
            if old == created {
                return Err("create produced no new last node".into());
            }
            command(
                a,
                node_semantic_ref(a.into_raw(), g, created),
                "blueprint.node_delete",
                BTreeMap::new(),
                revision,
            )
        }
        11 => command(
            a,
            graph_semantic_ref(a.into_raw(), g),
            "blueprint.nodes_move",
            args(vec![
                (
                    "blueprint.nodes",
                    SemanticValue::List(vec![
                        SemanticValue::Reference(Box::new(node_semantic_ref(
                            a.into_raw(),
                            g,
                            float.id,
                        ))),
                        SemanticValue::Reference(Box::new(node_semantic_ref(
                            a.into_raw(),
                            g,
                            string.id,
                        ))),
                    ]),
                ),
                (
                    "blueprint.positions",
                    SemanticValue::List(vec![
                        SemanticValue::List(vec![
                            SemanticValue::Number(125. + turn),
                            SemanticValue::Number(150. + turn),
                        ]),
                        SemanticValue::List(vec![
                            SemanticValue::Number(365. + turn),
                            SemanticValue::Number(150. + turn),
                        ]),
                    ]),
                ),
            ]),
            revision,
        ),
        _ => unreachable!(),
    })
}

async fn sample(dir: &Path, nodes: usize, edits: usize, construction: &str) -> RunResult<()> {
    fs::create_dir_all(dir).map_err(err)?;
    let workload_steps = u64::try_from(edits)
        .map_err(err)?
        .checked_add(1)
        .ok_or("history step count overflow")?;
    write_json(
        &dir.join("recipe.json"),
        &json!({"schema":"cell.s0-native.v1","requested_nodes":nodes,"seed":0,"randomness":"No RNG in workload choices; formal lifecycle/Command IDs are generated and recorded; persisted body is frozen by digest.",
        "construction_mode":construction,
        "construction":if construction=="seeded" {"Diagnostic only: trusted ProjectCreationTemplate seeds current-codec NodeData/NodePresentation once through the real adapter and formal lifecycle. No per-node construction Commands; initial history/result retention differs from formal growth and must not substitute for it."} else {"Official BlueprintCreationTemplate then one node_create per node; initial ready node counts. Never clears initial history."},
        "seed_identity_recipe":if construction=="seeded" {"NamespacedIdGenerator(owner AssetId), label s0-seed/nodes/{index}; built-in Pin IDs derive from NodeId"} else {"formal node_create derives identities from complete confirmed request"},"kinds_cycle":KINDS,"edits":edits,"groups_cycle":GROUPS,"save_after_edits":edits/2,
        "measurement":"Each command: accept; headless author materialization; individual flush. Command setup reads, request serialization, effect oracle, and filesystem inventory excluded from these timings. No normal batching benchmark here.",
        "cold_lifecycle":{"phases":["initial","history","redo","final"],"total_workload_steps":workload_steps,"retention_entry_limit":RETAINED_HISTORY_LIMIT,
            "scope":"After the original cold continuation Save: new process reopens, undoes the exact retained workload suffix including the continuation, then another process reopens the nonempty Redo branch and redoes it; final Save and new-process verification preserve exact author/Saved bytes, revision, cursor and exposed history."},
        "not_covered":["Undo/Redo before the workload construction baseline and UndoSave/RedoSave","route replacement and high-degree deletion","large text and complex property","normal batched flush","natural checkpoint count assertions","GC","kill/interruption and OS-cold-cache reopen","full construction history identity/order: public Port only exposes history counts"],
        "counters":"Existing process-wide captures; cumulative snapshots at accept/read/flush boundaries, attempts may nest and must not be summed as unique calls. Isolated test process required.",
        "not_instrumented":["GUI input/ACK/present/busy","prepare/reducer/encoding subphases","page reads","IO write calls","RSS/temporary peak","GC","physical blocks"],
        "percentiles":"Raw samples only unless 5 independent runs x 200 samples per group are available; no stable p99 claim."}),
    );
    let p = provider(dir)?;
    let start = Instant::now();
    let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: format!("S0 {nodes} Blueprint"),
                locator: Some(ProjectLocator::DesktopPath(dir.join("project.cell"))),
            },
            PROFILE.into(),
        ))
        .await
        .into_session()
        .map_err(err)?;
    log(
        dir,
        json!({"stage":"create_project","ms":elapsed(start),"manifest":s.manifest()}),
    );
    let a = s
        .current_catalog()
        .map_err(err)?
        .assets
        .values()
        .find(|a| a.path.as_str() == "Graphs/S0.bp")
        .ok_or("template missing asset")?
        .id;
    let initial = read(&s, a).await?;
    let doc = decode_program(&initial.0).map_err(err)?;
    let g = target(&doc);
    let construction_start_cursor = s.edit_cursor().map_err(err)?;
    log(
        dir,
        json!({"stage":"construction_start","mode":construction,"cursor":construction_start_cursor,"history_counts":s.history_state().map_err(err)?}),
    );
    let initial_count = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes
        .len();
    for index in initial_count..nodes {
        let (_, revision) = read(&s, a).await?;
        if let Err(error) = measured(
            dir,
            &s,
            a,
            "construct",
            index,
            create(
                a,
                g,
                KINDS[(index - initial_count) % KINDS.len()],
                index,
                revision,
            ),
        )
        .await
        {
            log(
                dir,
                json!({"stage":"construction_first_red","requested_nodes":nodes,"accepted_cursor_seq":s.edit_cursor().map_err(err).ok().map(|c|c.seq),"accepted_created_nodes":s.edit_cursor().map_err(err).ok().and_then(|c|c.seq.checked_sub(construction_start_cursor.seq)),"attempted_node_index":index,"last_expected_node_count_before_attempt":index,"error":error,"remaining_matrix":"NOT RUN"}),
            );
            if let Ok((bytes, _)) = read(&s, a).await {
                fs::write(dir.join("last-readable.bp"), &bytes).map_err(err)?;
                log(
                    dir,
                    json!({"stage":"last_readable_fixture","fixture":describe(&bytes)?}),
                );
            }
            return Err(error);
        }
    }
    let (fixture, _) = read(&s, a).await?;
    fs::write(dir.join("fixture.bp"), &fixture).map_err(err)?;
    write_json(&dir.join("fixture.json"), &describe(&fixture)?);
    save(dir, &s, "construction baseline Preserve").await?;
    let mut history_states = vec![retain_history_state(dir, &s, a, 0, "construction").await?];
    let mut temporary = None;
    for index in 0..edits {
        if index == edits / 2 {
            save(dir, &s, "Save N before tail M").await?;
        }
        let cmd = sequence_command(&s, a, index, &mut temporary).await?;
        measured(dir, &s, a, GROUPS[index % GROUPS.len()], index, cmd).await?;
        history_states
            .push(retain_history_state(dir, &s, a, index + 1, GROUPS[index % GROUPS.len()]).await?);
    }
    write_new_json(
        &dir.join("history-states.json"),
        &json!({"asset":a,"edits":edits,"states":history_states}),
    )?;
    let expected_saved = saved(&s, a).await?;
    fs::write(dir.join("expected-saved.bp"), &expected_saved).map_err(err)?;
    let (expected, expected_revision) = read(&s, a).await?;
    fs::write(dir.join("expected-author.bp"), &expected).map_err(err)?;
    write_json(
        &dir.join("cold-request.json"),
        &json!({"asset":a,"expected_digest":db::BlobId::for_bytes(&expected),"expected_cursor":s.edit_cursor().map_err(err)?,"expected_history_counts":s.history_state().map_err(err)?,"expected_saved_digest":db::BlobId::for_bytes(&expected_saved),
            "expected_author_revision":expected_revision,"expected_project_revision":s.current_project_revision().map_err(err)?,
            "expected_dirty":s.has_unsaved_author_changes().map_err(err)?,"expected_saved_revision":saved_revision(&s,a)?,
            "source_pid":std::process::id()}),
    );
    s.flush_session_recovery().await.map_err(err)?;
    drop(s);
    drop(p);
    let initial_pid = cold_process(dir, ColdPhase::Initial)?;
    let history_request: Value =
        serde_json::from_slice(&fs::read(dir.join("cold-history-request.json")).map_err(err)?)
            .map_err(err)?;
    let history_steps =
        u64::try_from(history_states_for_request(dir, &history_request)?.len() - 1).map_err(err)?;
    let history_pid = cold_process(dir, ColdPhase::History)?;
    let redo_pid = cold_process(dir, ColdPhase::Redo)?;
    let final_pid = cold_process(dir, ColdPhase::Final)?;
    let mut child_pids = [initial_pid, history_pid, redo_pid, final_pid];
    child_pids.sort_unstable();
    if child_pids.windows(2).any(|pair| pair[0] == pair[1])
        || child_pids.contains(&std::process::id())
    {
        return Err("cold lifecycle requires four distinct child processes".into());
    }
    log(
        dir,
        json!({"stage":"cold_lifecycle_complete","phase":"parent","pid":std::process::id(),"success":true,
            "initial_pid":initial_pid,"history_pid":history_pid,"redo_pid":redo_pid,"final_pid":final_pid,
            "undo_steps":history_steps,"redo_steps":history_steps,"evicted_workload_steps":workload_steps-history_steps}),
    );
    log(
        dir,
        json!({"stage":"sample_complete","requested_nodes":nodes,"edits":edits,"cold_process":true}),
    );
    Ok(())
}

#[test]
#[ignore = "Opt-in real Native filesystem baseline; potentially large retained history"]
fn blueprint_storage_s0_native_baseline() {
    let run = std::env::var("CELL_S0_RUN")
        .unwrap_or_else(|_| format!("run-{}", SystemIdGenerator.generate::<ProjectCommandId>()));
    assert!(
        !run.is_empty()
            && run != "."
            && run != ".."
            && run
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')),
        "run is a simple directory name"
    );
    let task_root = task_root().unwrap();
    fs::create_dir_all(&task_root).unwrap();
    let root = task_root.canonicalize().unwrap().join(run);
    fs::create_dir(&root).expect("never reuse or overwrite run evidence");
    let nodes = std::env::var("CELL_S0_NODES").unwrap_or_else(|_| "100,600,700".into());
    let construction = std::env::var("CELL_S0_CONSTRUCTION").unwrap_or_else(|_| "formal".into());
    assert!(
        matches!(construction.as_str(), "formal" | "seeded"),
        "CELL_S0_CONSTRUCTION must be formal or seeded"
    );
    let edits: usize = std::env::var("CELL_S0_EDITS")
        .unwrap_or_else(|_| "12".into())
        .parse()
        .unwrap();
    let mut results = Vec::new();
    for n in nodes.split(',').map(|s| s.parse::<usize>().unwrap()) {
        let dir = root.join(n.to_string());
        assert!(!dir.exists(), "never overwrite baseline evidence");
        let result = pollster::block_on(sample(&dir, n, edits, &construction));
        write_json(
            &dir.join("outcome.json"),
            &json!({"requested_nodes":n,"edits":edits,"construction_mode":construction,"passed_headless_sample":result.is_ok(),"error":result.as_ref().err()}),
        );
        results.push(json!({"nodes":n,"ok":result.is_ok(),"error":result.err()}));
    }
    write_json(&root.join("outcomes.json"), &json!(results));
    assert!(
        results.iter().all(|r| r["ok"] == true),
        "S0 baseline contains red samples; raw evidence {}",
        root.display()
    );
}

#[test]
#[ignore = "Only launched as independent cold process by S0 parent"]
fn s0_cold_child() {
    let Ok(dir) = std::env::var("CELL_S0_COLD_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir).canonicalize().unwrap();
    assert!(
        dir.starts_with(task_root().unwrap().canonicalize().unwrap()),
        "cold child may only open task-owned evidence"
    );
    pollster::block_on(async {
        let request: Value =
            serde_json::from_slice(&fs::read(dir.join("cold-request.json")).unwrap()).unwrap();
        let a: db::AssetId = serde_json::from_value(request["asset"].clone()).unwrap();
        let p = provider(&dir).unwrap();
        let counters = Counters::start();
        let start = Instant::now();
        let opened = p
            .open_project(
                ProjectLocator::DesktopPath(dir.join("project.cell")),
                ProjectAccessMode::Writable,
            )
            .await;
        let open_ms = elapsed(start);
        let after_open = counters.snapshot();
        if let Err(e) = &opened {
            log(
                &dir,
                json!({"stage":"cold_open","phase":"initial","pid":std::process::id(),"open_ms":open_ms,"error":err(e)}),
            );
        }
        let s = opened.unwrap();
        let read_start = Instant::now();
        let (bytes, revision) = read(&s, a).await.unwrap();
        log(
            &dir,
            json!({"stage":"cold_open","phase":"initial","pid":std::process::id(),"open_ms":open_ms,"author_read_ms":elapsed(read_start),"counters_cumulative":{"after_open":after_open,"after_author_read":counters.snapshot()},"actual_digest":db::BlobId::for_bytes(&bytes),"fixture":describe(&bytes).unwrap()}),
        );
        drop(counters);
        assert_eq!(
            saved(&s, a).await.unwrap(),
            fs::read(dir.join("expected-saved.bp")).unwrap(),
            "cold exact Saved bytes"
        );
        assert_eq!(
            saved_revision(&s, a).unwrap(),
            request["expected_saved_revision"],
            "cold recovery preserves exact Saved AssetRevisionId"
        );
        let expected_cursor: ProjectEditCursor =
            serde_json::from_value(request["expected_cursor"].clone()).unwrap();
        let expected_history: ProjectHistoryState =
            serde_json::from_value(request["expected_history_counts"].clone()).unwrap();
        assert_eq!(
            s.edit_cursor().unwrap(),
            expected_cursor,
            "cold recovery preserves exact session/cursor"
        );
        assert_eq!(
            s.history_state().unwrap(),
            expected_history,
            "cold recovery preserves exposed history counts"
        );
        assert_eq!(
            bytes,
            fs::read(dir.join("expected-author.bp")).unwrap(),
            "cold author preserves complete bytes/IDs"
        );
        assert_eq!(
            revision,
            request["expected_author_revision"].as_u64().unwrap(),
            "cold author preserves the original author revision"
        );
        assert_eq!(
            serde_json::to_value(s.current_project_revision().unwrap()).unwrap(),
            request["expected_project_revision"],
            "cold recovery preserves the published project revision"
        );
        assert_eq!(
            s.has_unsaved_author_changes().unwrap(),
            request["expected_dirty"].as_bool().unwrap(),
            "cold recovery preserves the author/Saved distinction"
        );
        assert_ne!(
            request["source_pid"].as_u64().unwrap(),
            u64::from(std::process::id()),
            "cold recovery runs in a different process from construction"
        );
        let mut temporary = None;
        let cmd = sequence_command(&s, a, 12000, &mut temporary)
            .await
            .unwrap();
        measured(&dir, &s, a, "cold_continue_title", 12000, cmd)
            .await
            .unwrap();
        let (continued_author, continued_revision) = read(&s, a).await.unwrap();
        let continued_cursor = s.edit_cursor().unwrap();
        let continued_history = s.history_state().unwrap();
        write_new_bytes(&dir.join("expected-continued-author.bp"), &continued_author).unwrap();
        assert!(
            s.has_unsaved_author_changes().unwrap(),
            "cold continuation must be dirty before its formal Save"
        );
        let save_start = Instant::now();
        save(&dir, &s, "cold continuation Preserve").await.unwrap();
        let continued_saved = saved(&s, a).await.unwrap();
        assert_eq!(
            continued_saved, continued_author,
            "cold continuation Save publishes the exact edited author bytes"
        );
        let (author_after_save, revision_after_save) = read(&s, a).await.unwrap();
        assert_eq!(
            author_after_save, continued_author,
            "cold continuation Save preserves author bytes"
        );
        assert_eq!(
            revision_after_save, continued_revision,
            "cold continuation Save preserves author revision"
        );
        assert!(
            !s.has_unsaved_author_changes().unwrap(),
            "cold continuation Save leaves no unsaved author changes"
        );
        // Preserve publishes Saved without adding an author checkpoint or
        // clearing either history branch; Save does not advance EditCursor.
        assert_eq!(
            s.edit_cursor().unwrap(),
            continued_cursor,
            "cold continuation Preserve Save keeps the exact author cursor"
        );
        assert_eq!(
            s.history_state().unwrap(),
            continued_history,
            "cold continuation Preserve Save keeps exposed Undo/Redo history"
        );
        let save_and_verify_ms = elapsed(save_start);
        let recipe: Value =
            serde_json::from_slice(&fs::read(dir.join("recipe.json")).unwrap()).unwrap();
        let workload_steps = recipe["edits"].as_u64().unwrap().checked_add(1).unwrap();
        let steps = workload_steps.min(u64::try_from(continued_history.undo_len).unwrap());
        let digest = db::BlobId::for_bytes(&continued_author);
        let continued_saved_revision = saved_revision(&s, a).unwrap();
        write_new_json(
            &dir.join("cold-history-request.json"),
            &json!({"phase":"history","asset":a,"source_pid":std::process::id(),
                "expected_author_file":"expected-continued-author.bp","expected_saved_file":"expected-continued-author.bp",
                "expected_digest":digest,"expected_saved_digest":digest,
                "expected_author_revision":continued_revision,"expected_project_revision":s.current_project_revision().unwrap(),
                "expected_cursor":continued_cursor,"expected_history_counts":continued_history,"expected_dirty":false,
                "expected_saved_revision":continued_saved_revision,
                "undo_steps":steps,"redo_steps":steps,"undo_completed":0,"redo_completed":0,
                "continuation_state":{"state_index":workload_steps,"group":"cold_continue_title","author_file":"expected-continued-author.bp",
                    "digest":digest,"author_revision":continued_revision,"origin_cursor":continued_cursor,"origin_history_counts":continued_history},
                "roundtrip_start":{"cursor":continued_cursor,"history_counts":continued_history,
                    "author_revision":continued_revision,"digest":digest,"saved_revision":continued_saved_revision,
                    "project_revision":s.current_project_revision().unwrap()}}),
        )
        .unwrap();
        log(
            &dir,
            json!({"stage":"cold_continue_save","phase":"initial","pid":std::process::id(),"success":true,
                "save_and_verify_ms":save_and_verify_ms,"saved_digest":db::BlobId::for_bytes(&continued_saved),
                "author_revision":continued_revision,"cursor":continued_cursor,"history_counts":continued_history,
                "project_revision":s.current_project_revision().unwrap(),
                "saved_revision":continued_saved_revision,"actual_saved_revision":continued_saved_revision,
                "dirty":false,"history_policy":"Preserve","unchanged_author_cursor_history":true}),
        );
    });
}

fn lifecycle_check(ok: bool, message: &str) -> RunResult<()> {
    if ok { Ok(()) } else { Err(message.into()) }
}

fn cold_followup_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("CELL_S0_COLD_DIR")?)
        .canonicalize()
        .unwrap();
    assert!(
        dir.starts_with(task_root().unwrap().canonicalize().unwrap()),
        "cold child may only open task-owned evidence"
    );
    Some(dir)
}

async fn reopen_checked(
    dir: &Path,
    request_file: &str,
    phase: &str,
    open_stage: &str,
    checked_stage: &str,
) -> RunResult<(
    ProjectStoreProviderHandle,
    ProjectSessionHandle,
    db::AssetId,
    Value,
)> {
    let request: Value =
        serde_json::from_slice(&fs::read(dir.join(request_file)).map_err(err)?).map_err(err)?;
    lifecycle_check(request["phase"] == phase, "wrong cold lifecycle phase")?;
    let source_pid = request["source_pid"]
        .as_u64()
        .ok_or("missing source process ID")?;
    lifecycle_check(
        source_pid != u64::from(std::process::id()),
        "follow-up must run in a different process from its source",
    )?;
    let expected_author = expected_bytes(
        dir,
        &request["expected_author_file"],
        &request["expected_digest"],
    )?;
    let expected_saved = expected_bytes(
        dir,
        &request["expected_saved_file"],
        &request["expected_saved_digest"],
    )?;
    let a: db::AssetId = serde_json::from_value(request["asset"].clone()).map_err(err)?;
    let p = provider(dir)?;
    let counters = Counters::start();
    let start = Instant::now();
    let opened = p
        .open_project(
            ProjectLocator::DesktopPath(dir.join("project.cell")),
            ProjectAccessMode::Writable,
        )
        .await;
    let open_ms = elapsed(start);
    let after_open = counters.snapshot();
    let s = match opened {
        Ok(s) => s,
        Err(e) => {
            log(
                dir,
                json!({"stage":open_stage,"phase":phase,"pid":std::process::id(),
                    "open_ms":open_ms,"error":err(&e)}),
            );
            return Err(err(e));
        }
    };
    log(
        dir,
        json!({"stage":open_stage,"phase":phase,"pid":std::process::id(),"open_ms":open_ms}),
    );
    let read_start = Instant::now();
    let (author, revision) = read(&s, a).await?;
    let actual_saved = saved(&s, a).await?;
    let actual_saved_revision = saved_revision(&s, a)?;
    let cursor = s.edit_cursor().map_err(err)?;
    let history = s.history_state().map_err(err)?;
    let dirty = s.has_unsaved_author_changes().map_err(err)?;
    let project_revision = s.current_project_revision().map_err(err)?;
    lifecycle_check(
        author == expected_author,
        "reopen changed complete author bytes/IDs",
    )?;
    lifecycle_check(
        actual_saved == expected_saved,
        "reopen changed complete Saved bytes",
    )?;
    lifecycle_check(
        actual_saved_revision == request["expected_saved_revision"],
        "reopen changed exact Saved AssetRevisionId",
    )?;
    lifecycle_check(
        request["expected_author_revision"].as_u64() == Some(revision),
        "reopen changed author revision",
    )?;
    lifecycle_check(
        serde_json::to_value(&project_revision).map_err(err)?
            == request["expected_project_revision"],
        "reopen changed published project revision",
    )?;
    lifecycle_check(
        serde_json::to_value(&cursor).map_err(err)? == request["expected_cursor"],
        "reopen changed exact session/cursor",
    )?;
    lifecycle_check(
        serde_json::to_value(&history).map_err(err)? == request["expected_history_counts"],
        "reopen changed exposed Undo/Redo history",
    )?;
    lifecycle_check(
        request["expected_dirty"].as_bool() == Some(dirty),
        "reopen changed the author/Saved dirty distinction",
    )?;
    log(
        dir,
        json!({"stage":checked_stage,"phase":phase,"pid":std::process::id(),"source_pid":request["source_pid"],
            "success":true,"open_ms":open_ms,"read_and_verify_ms":elapsed(read_start),
            "author_revision":revision,"expected_author_revision":request["expected_author_revision"],
            "project_revision":project_revision,"expected_project_revision":request["expected_project_revision"],
            "cursor":cursor,"expected_cursor":request["expected_cursor"],
            "history_counts":history,"expected_history_counts":request["expected_history_counts"],
            "actual_author_digest":db::BlobId::for_bytes(&author),"expected_author_digest":request["expected_digest"],
            "saved_digest":db::BlobId::for_bytes(&actual_saved),"actual_saved_digest":db::BlobId::for_bytes(&actual_saved),
            "expected_saved_digest":request["expected_saved_digest"],
            "saved_revision":actual_saved_revision,"actual_saved_revision":actual_saved_revision,
            "expected_saved_revision":request["expected_saved_revision"],
            "author_bytes_equal":true,"saved_bytes_equal":true,"dirty":dirty,"expected_dirty":request["expected_dirty"],
            "undo_steps":request["undo_steps"],"redo_steps":request["redo_steps"],
            "undo_completed":request["undo_completed"],"redo_completed":request["redo_completed"],
            "counters_cumulative":{"after_open":after_open,"after_verify":counters.snapshot()}}),
    );
    Ok((p, s, a, request))
}

struct HistoryStep<'a> {
    phase: &'static str,
    undo: bool,
    step: usize,
    steps: usize,
    before: &'a Value,
    after: &'a Value,
    expected_history: Value,
    expected_saved_revision: &'a Value,
    expected_project_revision: &'a Value,
}

async fn history_step(
    dir: &Path,
    s: &ProjectSessionHandle,
    a: db::AssetId,
    expected_saved: &[u8],
    step: HistoryStep<'_>,
) -> RunResult<()> {
    let stage = if step.undo {
        "cold_history_undo"
    } else {
        "cold_history_redo"
    };
    let cmd = if step.undo {
        ProjectCommand::Undo
    } else {
        ProjectCommand::Redo
    };
    let expected_before = expected_bytes(dir, &step.before["author_file"], &step.before["digest"])?;
    let expected_after = expected_bytes(dir, &step.after["author_file"], &step.after["digest"])?;
    let (before, before_revision) = read(s, a).await?;
    lifecycle_check(
        before == expected_before,
        "history step did not start at its immutable oracle",
    )?;
    lifecycle_check(
        step.before["author_revision"].as_u64() == Some(before_revision),
        "history step started at a different author revision",
    )?;
    lifecycle_check(
        before != expected_after,
        "history oracle must describe a real edit",
    )?;
    let before_cursor = s.edit_cursor().map_err(err)?;
    let before_history = s.history_state().map_err(err)?;
    let before_saved_revision = saved_revision(s, a)?;
    let before_project_revision =
        serde_json::to_value(s.current_project_revision().map_err(err)?).map_err(err)?;
    lifecycle_check(
        before_saved_revision == *step.expected_saved_revision
            && before_project_revision == *step.expected_project_revision,
        "history command started from a different Saved publication",
    )?;
    let cid = SystemIdGenerator.generate();
    log(
        dir,
        json!({"stage":"cold_history_request","phase":step.phase,"pid":std::process::id(),
            "operation_group":stage,"step":step.step,"steps":step.steps,"command_id":cid,"command":cmd,
            "before_cursor":before_cursor,"before_revision":before_revision,"before_history_counts":before_history,
            "before_saved_revision":before_saved_revision,"before_project_revision":before_project_revision,
            "expected_author_digest":step.after["digest"],"expected_author_revision":step.after["author_revision"]}),
    );
    let start = Instant::now();
    let result = s
        .accept_session_edit(
            cid,
            cmd,
            format!("S0 {stage} {}/{}", step.step, step.steps),
            s.current_project_revision().map_err(err)?,
            before_cursor,
        )
        .await;
    let accept_ms = elapsed(start);
    let verified: RunResult<Value> = async {
        let result = result.map_err(err)?;
        lifecycle_check(
            result.status == ProjectSessionEditStatus::AcceptedInSession,
            &format!("history command was not accepted: {result:?}"),
        )?;
        lifecycle_check(result.from == before_cursor, "history receipt has the wrong source cursor")?;
        lifecycle_check(
            result.to.session == before_cursor.session && result.to.seq == before_cursor.seq + 1,
            "history command must advance the original session cursor by one",
        )?;
        let (after, after_revision) = read(s, a).await?;
        lifecycle_check(after == expected_after, "history command changed complete bytes/IDs/order")?;
        lifecycle_check(
            step.after["author_revision"].as_u64() == Some(after_revision),
            "history command did not restore the expected author revision",
        )?;
        let after_cursor = s.edit_cursor().map_err(err)?;
        let after_history = s.history_state().map_err(err)?;
        lifecycle_check(after_cursor == result.to, "history receipt differs from installed cursor")?;
        lifecycle_check(
            serde_json::to_value(&after_history).map_err(err)? == step.expected_history,
            "history command moved the wrong Undo/Redo stack entry",
        )?;
        let flush_start = Instant::now();
        let durable = s.flush_session_recovery().await.map_err(err)?;
        let flush_ms = elapsed(flush_start);
        lifecycle_check(durable == result.to.seq, "history flush did not cover the accepted cursor")?;
        let actual_saved = saved(s, a).await?;
        lifecycle_check(actual_saved == expected_saved, "author Undo/Redo changed exact Saved")?;
        let after_saved_revision = saved_revision(s, a)?;
        let after_project_revision = serde_json::to_value(s.current_project_revision().map_err(err)?).map_err(err)?;
        lifecycle_check(
            after_saved_revision == *step.expected_saved_revision
                && after_project_revision == *step.expected_project_revision,
            "author Undo/Redo changed Saved identity or published project revision",
        )?;
        let dirty = s.has_unsaved_author_changes().map_err(err)?;
        lifecycle_check(after == expected_saved || dirty, "unsaved history state was reported clean")?;
        Ok(json!({"stage":stage,"phase":step.phase,"pid":std::process::id(),"success":true,
            "step":step.step,"steps":step.steps,"state_index":step.after["state_index"],"group":step.after["group"],
            "command_id":cid,"status":format!("{:?}",result.status),"accept_ms":accept_ms,"flush_ms":flush_ms,"flush_seq":durable,
            "before_cursor":before_cursor,"after_cursor":after_cursor,"from":result.from,"to":result.to,
            "before_revision":before_revision,"after_revision":after_revision,"expected_author_revision":step.after["author_revision"],
            "before_history_counts":before_history,"after_history_counts":after_history,"expected_history_counts":step.expected_history,
            "actual_author_digest":db::BlobId::for_bytes(&after),"expected_author_digest":step.after["digest"],
            "author_bytes_equal":true,"saved_digest":db::BlobId::for_bytes(&actual_saved),"actual_saved_digest":db::BlobId::for_bytes(&actual_saved),
            "expected_saved_digest":db::BlobId::for_bytes(expected_saved),"saved_unchanged":true,"dirty":dirty,
            "before_saved_revision":before_saved_revision,"after_saved_revision":after_saved_revision,
            "expected_saved_revision":step.expected_saved_revision,
            "before_project_revision":before_project_revision,"after_project_revision":after_project_revision,
            "expected_project_revision":step.expected_project_revision,
            "diagnostics":result.diagnostics}))
    }
    .await;
    match verified {
        Ok(event) => {
            log(dir, event);
            Ok(())
        }
        Err(error) => {
            log(
                dir,
                json!({"stage":stage,"phase":step.phase,"pid":std::process::id(),"success":false,
                    "step":step.step,"steps":step.steps,"command_id":cid,"accept_ms":accept_ms,
                    "before_cursor":before_cursor,"before_revision":before_revision,"before_history_counts":before_history,
                    "after_cursor":s.edit_cursor().map_err(err).ok(),"error":error}),
            );
            Err(error)
        }
    }
}

#[test]
#[ignore = "Only launched as the independent post-Save Undo process by S0 parent"]
fn s0_cold_reopen_history_child() {
    let Some(dir) = cold_followup_dir() else {
        return;
    };
    pollster::block_on(async {
        let (_p, s, a, request) = reopen_checked(
            &dir, "cold-history-request.json", "history", "cold_reopen_open", "cold_reopen_checked",
        ).await?;
        let states = history_states_for_request(&dir, &request)?;
        let steps = states.len() - 1;
        let start_history: ProjectHistoryState =
            serde_json::from_value(request["roundtrip_start"]["history_counts"].clone()).map_err(err)?;
        lifecycle_check(
            start_history.undo_len >= steps && start_history.redo_len == 0,
            "cold history fixture must contain the exact retained workload window and no initial Redo branch",
        )?;
        let expected_saved = expected_bytes(&dir, &request["expected_saved_file"], &request["expected_saved_digest"])?;
        for step in 1..=steps {
            let index = steps - step;
            history_step(&dir, &s, a, &expected_saved, HistoryStep {
                phase: "history", undo: true, step, steps,
                before: &states[index + 1], after: &states[index],
                expected_history: history_counts(start_history.undo_len - step, step),
                expected_saved_revision: &request["expected_saved_revision"],
                expected_project_revision: &request["roundtrip_start"]["project_revision"],
            }).await?;
        }
        let expected_history = history_counts(start_history.undo_len - steps, steps);
        let (undone_author, undone_revision) = read(&s, a).await?;
        let undone_saved = saved(&s, a).await?;
        lifecycle_check(
            undone_author == expected_bytes(&dir, &states[0]["author_file"], &states[0]["digest"])?
                && undone_saved == expected_saved,
            "completed Undo sequence changed its verified author or Saved",
        )?;
        lifecycle_check(
            s.has_unsaved_author_changes().map_err(err)?,
            "fully undone author must remain distinct from the continuation Saved version",
        )?;
        let mut next = request.clone();
        next["phase"] = json!("redo");
        next["source_pid"] = json!(std::process::id());
        next["expected_author_file"] = states[0]["author_file"].clone();
        next["expected_digest"] = states[0]["digest"].clone();
        next["expected_author_revision"] = states[0]["author_revision"].clone();
        next["expected_project_revision"] = request["roundtrip_start"]["project_revision"].clone();
        next["expected_cursor"] = serde_json::to_value(s.edit_cursor().map_err(err)?).map_err(err)?;
        next["expected_history_counts"] = expected_history.clone();
        next["expected_dirty"] = json!(true);
        next["undo_completed"] = json!(steps);
        write_new_json(&dir.join("cold-redo-request.json"), &next)?;
        log(&dir, json!({"stage":"cold_history_undo_complete","phase":"history","pid":std::process::id(),
            "success":true,"undo_steps":steps,"redo_steps":steps,"cursor":next["expected_cursor"],
            "history_counts":expected_history,"author_revision":undone_revision,
            "actual_author_digest":db::BlobId::for_bytes(&undone_author),"expected_author_digest":states[0]["digest"],
            "actual_saved_digest":db::BlobId::for_bytes(&undone_saved),"expected_saved_digest":request["expected_saved_digest"],
            "saved_digest":db::BlobId::for_bytes(&undone_saved),"dirty":true,"saved_unchanged":true}));
        Ok::<(), String>(())
    })
    .unwrap();
}

#[test]
#[ignore = "Only launched as the independent nonempty-Redo recovery process by S0 parent"]
fn s0_cold_redo_child() {
    let Some(dir) = cold_followup_dir() else {
        return;
    };
    pollster::block_on(async {
        let (_p, s, a, request) = reopen_checked(
            &dir, "cold-redo-request.json", "redo", "cold_redo_reopen_open", "cold_redo_reopen_checked",
        ).await?;
        let states = history_states_for_request(&dir, &request)?;
        let steps = states.len() - 1;
        let start_history: ProjectHistoryState =
            serde_json::from_value(request["roundtrip_start"]["history_counts"].clone()).map_err(err)?;
        lifecycle_check(start_history.undo_len >= steps, "roundtrip initial history is too short")?;
        let expected_saved = expected_bytes(&dir, &request["expected_saved_file"], &request["expected_saved_digest"])?;
        for step in 1..=steps {
            history_step(&dir, &s, a, &expected_saved, HistoryStep {
                phase: "redo", undo: false, step, steps,
                before: &states[step - 1], after: &states[step],
                expected_history: history_counts(start_history.undo_len - steps + step, steps - step),
                expected_saved_revision: &request["expected_saved_revision"],
                expected_project_revision: &request["roundtrip_start"]["project_revision"],
            }).await?;
        }
        let expected_author = expected_bytes(&dir, &states[steps]["author_file"], &states[steps]["digest"])?;
        let (author, revision) = read(&s, a).await?;
        let cursor = s.edit_cursor().map_err(err)?;
        let history = s.history_state().map_err(err)?;
        let start_cursor: ProjectEditCursor =
            serde_json::from_value(request["roundtrip_start"]["cursor"].clone()).map_err(err)?;
        lifecycle_check(author == expected_author, "full history roundtrip changed the continuation author")?;
        lifecycle_check(
            request["roundtrip_start"]["author_revision"].as_u64() == Some(revision),
            "full history roundtrip changed the continuation author revision",
        )?;
        lifecycle_check(
            history == start_history && cursor.session == start_cursor.session
                && cursor.seq == start_cursor.seq + 2 * steps as u64,
            "full history roundtrip changed the original stack or cursor lineage",
        )?;
        let roundtrip_saved = saved(&s, a).await?;
        lifecycle_check(roundtrip_saved == expected_saved, "full history roundtrip changed exact Saved")?;
        let roundtrip_saved_revision = saved_revision(&s, a)?;
        lifecycle_check(
            roundtrip_saved_revision == request["expected_saved_revision"],
            "full history roundtrip changed the original Saved identity",
        )?;
        let dirty_before = s.has_unsaved_author_changes().map_err(err)?;
        log(&dir, json!({"stage":"cold_history_roundtrip","phase":"redo","pid":std::process::id(),"success":true,
            "undo_steps":steps,"redo_steps":steps,"start_cursor":start_cursor,"cursor":cursor,"history_counts":history,
            "author_revision":revision,"actual_author_digest":db::BlobId::for_bytes(&author),
            "expected_author_digest":states[steps]["digest"],"saved_digest":db::BlobId::for_bytes(&roundtrip_saved),
            "actual_saved_digest":db::BlobId::for_bytes(&roundtrip_saved),"expected_saved_digest":request["expected_saved_digest"],
            "saved_revision":roundtrip_saved_revision,"actual_saved_revision":roundtrip_saved_revision,
            "expected_saved_revision":request["expected_saved_revision"],
            "project_revision":s.current_project_revision().map_err(err)?,
            "expected_project_revision":request["roundtrip_start"]["project_revision"],
            "saved_unchanged":true,"dirty":dirty_before}));
        let save_start = Instant::now();
        let before_project_revision = s.current_project_revision().map_err(err)?;
        let save_status = save(&dir, &s, "cold history roundtrip Preserve").await?;
        let (after_author, after_revision) = read(&s, a).await?;
        let after_saved = saved(&s, a).await?;
        let after_saved_revision = saved_revision(&s, a)?;
        let after_project_revision = s.current_project_revision().map_err(err)?;
        lifecycle_check(after_author == expected_author, "history Preserve changed the author bytes")?;
        lifecycle_check(after_saved == expected_saved, "history Preserve changed exact Saved bytes")?;
        lifecycle_check(after_revision == revision, "history Preserve changed author revision")?;
        lifecycle_check(s.edit_cursor().map_err(err)? == cursor, "history Preserve changed exact cursor")?;
        lifecycle_check(s.history_state().map_err(err)? == history, "history Preserve changed the Undo/Redo stacks")?;
        lifecycle_check(!s.has_unsaved_author_changes().map_err(err)?, "history Preserve left the author dirty")?;
        lifecycle_check(
            save_status != ProjectCommandStatus::Validated || after_saved_revision == roundtrip_saved_revision,
            "validated history Preserve changed Saved AssetRevisionId",
        )?;
        let save_and_verify_ms = elapsed(save_start);
        let mut next = request.clone();
        next["phase"] = json!("final");
        next["source_pid"] = json!(std::process::id());
        next["expected_author_file"] = states[steps]["author_file"].clone();
        next["expected_digest"] = states[steps]["digest"].clone();
        next["expected_author_revision"] = states[steps]["author_revision"].clone();
        next["expected_project_revision"] = serde_json::to_value(after_project_revision).map_err(err)?;
        next["expected_cursor"] = serde_json::to_value(&cursor).map_err(err)?;
        next["expected_history_counts"] = serde_json::to_value(&history).map_err(err)?;
        next["expected_saved_revision"] = after_saved_revision.clone();
        next["expected_dirty"] = json!(false);
        next["redo_completed"] = json!(steps);
        write_new_json(&dir.join("cold-final-request.json"), &next)?;
        log(&dir, json!({"stage":"cold_history_save","phase":"redo","pid":std::process::id(),"success":true,
            "undo_steps":steps,"redo_steps":steps,"save_status":format!("{save_status:?}"),
            "save_and_verify_ms":save_and_verify_ms,"dirty_before":dirty_before,"dirty":false,"history_policy":"Preserve",
            "author_revision":revision,"cursor":cursor,"history_counts":history,
            "before_project_revision":before_project_revision,"after_project_revision":after_project_revision,
            "project_revision":after_project_revision,
            "actual_author_digest":db::BlobId::for_bytes(&after_author),"expected_author_digest":states[steps]["digest"],
            "saved_digest":db::BlobId::for_bytes(&after_saved),"actual_saved_digest":db::BlobId::for_bytes(&after_saved),
            "expected_saved_digest":request["expected_saved_digest"],
            "before_saved_revision":roundtrip_saved_revision,"after_saved_revision":after_saved_revision,
            "saved_revision":after_saved_revision,"actual_saved_revision":after_saved_revision,
            "unchanged_author_cursor_history":true}));
        Ok::<(), String>(())
    })
    .unwrap();
}

#[test]
#[ignore = "Only launched as the final independent saved-history verification process by S0 parent"]
fn s0_cold_final_reopen_child() {
    let Some(dir) = cold_followup_dir() else {
        return;
    };
    pollster::block_on(reopen_checked(
        &dir,
        "cold-final-request.json",
        "final",
        "cold_final_reopen_open",
        "cold_final_reopen_checked",
    ))
    .unwrap();
}
