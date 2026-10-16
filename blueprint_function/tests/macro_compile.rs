//! Compile real consumers against a locked SDK build with this test's features.
//! Cargo's artifact stream identifies the rlib; directory timestamps do not.

#![cfg(all(feature = "macros", not(target_arch = "wasm32")))]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn sdk_artifact(root: &Path, sdk_directory: &Path) -> PathBuf {
    let manifest = sdk_directory.join("Cargo.toml").canonicalize().unwrap();
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(sdk_directory)
        .arg("build")
        .arg("--locked")
        .arg("--offline")
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--package")
        .arg("cell_blueprint_function")
        .arg("--target-dir")
        .arg(root.join("cargo-target"))
        .arg("--message-format=json-render-diagnostics")
        .arg("--features")
        .arg("macros");
    // Use a separate target directory to avoid holding the outer cargo test's
    // artifact lock. The SDK manifest remains in its real workspace, so this
    // build uses the repository lockfile and cannot resolve an alternate graph.
    if !cfg!(feature = "default") {
        cargo.arg("--no-default-features");
    }
    let output = cargo
        .output()
        .expect("Cargo must be available for compile-contract tests");
    fs::write(root.join("sdk-build.stdout.jsonl"), &output.stdout).unwrap();
    fs::write(root.join("sdk-build.stderr.log"), &output.stderr).unwrap();
    assert!(
        output.status.success(),
        "locked SDK fixture build failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout),
    );
    let expected_features: Vec<&str> = if cfg!(feature = "default") {
        vec!["default", "macros"]
    } else {
        vec!["macros"]
    };
    let mut artifacts = Vec::new();
    for line in output
        .stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let record: serde_json::Value =
            serde_json::from_slice(line).expect("Cargo must emit JSON messages");
        if record["reason"] != "compiler-artifact"
            || record["target"]["name"] != "cell_blueprint_function"
        {
            continue;
        }
        let artifact_manifest =
            Path::new(record["manifest_path"].as_str().expect("artifact manifest"))
                .canonicalize()
                .unwrap();
        assert_eq!(
            artifact_manifest, manifest,
            "artifact must come from the current SDK source"
        );
        let mut features: Vec<&str> = record["features"]
            .as_array()
            .expect("artifact features")
            .iter()
            .map(|feature| feature.as_str().expect("feature name"))
            .collect();
        features.sort_unstable();
        assert_eq!(
            features, expected_features,
            "artifact features must match this test binary"
        );
        for filename in record["filenames"].as_array().expect("artifact files") {
            let path = PathBuf::from(filename.as_str().expect("artifact path"));
            if path
                .extension()
                .is_some_and(|extension| extension == "rlib")
            {
                artifacts.push(path);
            }
        }
    }
    assert_eq!(
        artifacts.len(),
        1,
        "expected one exact SDK rlib from Cargo's artifact stream"
    );
    artifacts.pop().unwrap()
}

fn compile(
    directory: &Path,
    dependencies: &Path,
    sdk: &Path,
    name: &str,
    source: &str,
) -> std::process::Output {
    let source_path = directory.join(format!("{name}.rs"));
    fs::write(&source_path, source).unwrap();
    Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("--edition=2024")
        .arg("--crate-type=lib")
        .arg("--emit=metadata")
        .arg("--crate-name")
        .arg(name)
        .arg("--extern")
        .arg(format!("renamed_sdk={}", sdk.display()))
        .arg("-L")
        .arg(format!("dependency={}", dependencies.display()))
        .arg(&source_path)
        .arg("-o")
        .arg(directory.join(format!("{name}.rmeta")))
        .env("CARGO_MANIFEST_DIR", directory)
        .env("CARGO_PKG_NAME", "cell-function-macro-contract-probe")
        .output()
        .expect("rustc must be available for compile-contract tests")
}

#[test]
fn real_macro_consumers_accept_aliases_and_reject_contract_violations() {
    let executable = std::env::current_exe().unwrap();
    let profile_directory = executable
        .parent()
        .and_then(Path::parent)
        .expect("Cargo integration tests run in the target profile's deps directory");
    let root = std::env::var_os("CELL_FUNCTION_MACRO_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| profile_directory.join("cell-function-macro-compile"));
    fs::create_dir_all(&root).unwrap();
    let sdk_path = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sdk = sdk_artifact(&root, sdk_path);
    let dependencies = sdk.parent().unwrap().join("deps");
    // Cargo's reported rlib may itself live in deps rather than the profile
    // directory, depending on the target and Cargo version.
    let dependencies = if sdk
        .parent()
        .unwrap()
        .file_name()
        .is_some_and(|name| name == "deps")
    {
        sdk.parent().unwrap().to_owned()
    } else {
        dependencies
    };
    let directory = root.join(std::process::id().to_string());
    fs::create_dir_all(&directory).unwrap();
    // proc-macro-crate must discover a renamed dependency, as it would in a
    // normal consumer. rustc uses the matching --extern alias above.
    fs::write(directory.join("Cargo.toml"), format!(
        "[package]\nname = \"cell-function-macro-contract-probe\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[workspace]\n[dependencies]\nrenamed_sdk = {{ package = \"cell_blueprint_function\", path = {:?} }}\n",
        sdk_path.to_str().unwrap(),
    )).unwrap();

    let good = r#"
use renamed_sdk::{blueprint_function, blueprint_library, NodeResult, QueryContext, EffectContext, ScalarValue};
type Scalar = f64;
type Answer = NodeResult<(Scalar, i64)>;
#[blueprint_function(id="pair",version="1.0.0",pure,call="function",deterministic,
    inputs(value(id="value",default=0.5,min=0.0,max=1.0)),outputs(result(id="result"),count(id="count")))]
#[cfg_attr(all(), inline)]
pub fn pair(value: Scalar) -> Answer { Ok((value, 1)) }
#[blueprint_function(id="read",version="1.0.0",pure,call="function",reads="host",
    capabilities("ui.get_value"),outputs(result(id="result")))]
pub fn read(ctx: &QueryContext<'_>) -> NodeResult<f64> {
    <f64 as renamed_sdk::BlueprintScalar>::from_value(&ctx.get_bound_value()?)
}
#[blueprint_function(id="write",version="1.0.0",impure,call="function",reads="host",
    capabilities("ui.set_value"),inputs(value(id="value")))]
pub fn write(ctx: &mut EffectContext<'_>, value: f64) -> NodeResult<()> {
    ctx.set_bound_value(ScalarValue::Number(value))
}
type Text = String;
#[blueprint_function(id="greet",version="1.0.0",pure,call="function",deterministic,
    inputs(text(id="text",default="Cell",max_bytes=16)),
    parameters(repeat(id="repeat",default=2,min=1,max=3)),outputs(result(id="result")),
    errors(invalid(id="invalid",name="Invalid input",description="The caller supplied invalid input.")))]
pub fn greet(text: Text, repeat: i64) -> Text { format!("{text}-{repeat}") }
#[blueprint_function(id="hygiene",version="1.0.0",pure,call="function",deterministic,
    inputs(value(id="value")),outputs(result(id="result")))]
pub fn __cell_inputs(value: i64) -> i64 { value }
#[blueprint_function(id="disabled",version="1.0.0",pure,call="function",deterministic,
    inputs(value(id="value")),outputs(result(id="result")))]
#[cfg_attr(all(), inline, cfg(any()))]
fn disabled(value: MissingType) -> MissingType { value }
blueprint_library! {
    id:"org.example.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",
    functions:[pair,read,write,greet,__cell_inputs],
}
fn original_still_callable() { assert_eq!(pair(0.5).unwrap(),(0.5,1)); }
"#;
    let output = compile(&directory, &dependencies, &sdk, "valid_aliases", good);
    assert!(
        output.status.success(),
        "positive consumer failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let owned_good = r#"
use renamed_sdk::{blueprint_function,blueprint_library};
type Context=renamed_sdk::OwnedTaskContext;
type Output=renamed_sdk::NodeResult<(i64,String)>;
type Task=renamed_sdk::BlueprintTask<Output>;
#[blueprint_function(id="task",version="1.0.0",pure,call="task",observations=true,
    capabilities("cell.diagnostic.progress"),outputs(value(id="value"),text(id="text")))]
fn task(ctx:Context)->Task {ctx.finite_fold(2,0,|_,s,_|{*s+=1;Ok(())},|s|Ok((s,"ok".into()))).with_progress("rounds")}
blueprint_library!{id:"org.example.task",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",functions:[task]}
"#;
    let output = compile(
        &directory,
        &dependencies,
        &sdk,
        "owned_task_aliases",
        owned_good,
    );
    assert!(
        output.status.success(),
        "owned Task alias consumer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (name, source, expected) in [
        (
            "owned_task_function",
            owned_good
                .replace("call=\"task\"", "call=\"function\",deterministic")
                .replace("capabilities(\"cell.diagnostic.progress\"),", ""),
            "observations requires scalar compute Task",
        ),
        (
            "owned_task_typed",
            owned_good.replace("observations=true", "observations=true,typed=true"),
            "observations requires scalar compute Task",
        ),
        (
            "owned_task_buffer",
            owned_good.replace("observations=true", "observations=true,buffer=true"),
            "observations requires scalar compute Task",
        ),
        (
            "owned_task_wrong_capability",
            owned_good.replace("cell.diagnostic.progress", "cell.bound_scalar.read"),
            "observations requires scalar compute Task",
        ),
        (
            "owned_task_borrowed",
            owned_good.replace("ctx:Context", "ctx:&Context"),
            "first owned OwnedTaskContext",
        ),
        (
            "owned_task_wrong_context",
            owned_good.replace(
                "type Context=renamed_sdk::OwnedTaskContext",
                "type Context=i64",
            ),
            "mismatched types",
        ),
        (
            "owned_task_wrong_outputs",
            owned_good.replace(
                "type Output=renamed_sdk::NodeResult<(i64,String)>",
                "type Output=Vec<u8>",
            ),
            "BlueprintOutputs",
        ),
        (
            "owned_task_guest",
            owned_good.replace(
                "version:\"1.0.0\",functions",
                "version:\"1.0.0\",guest:true,functions",
            ),
            "owned observation Tasks cannot be guest exports",
        ),
    ] {
        let output = compile(&directory, &dependencies, &sdk, name, &source);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        assert!(
            errors.contains(expected),
            "{name}: expected {expected}, got {errors}"
        );
        fs::write(directory.join(format!("{name}.stderr.log")), &output.stderr).unwrap();
    }

    let bound_good = r#"
use renamed_sdk::{blueprint_function,blueprint_library,QueryContext,EffectContext,BlueprintScalar};
type Number=f64;type Answer=renamed_sdk::NodeResult<Number>;
#[blueprint_function(id="read",version="1.0.0",pure,call="function",reads="host",host_context="ui_widget",capabilities("ui.get_value"),outputs(value(id="value")))]
fn read(ctx:&QueryContext<'_>)->Answer { Number::from_value(&ctx.get_bound_value()?) }
#[blueprint_function(id="write",version="1.0.0",impure,call="function",reads="host",host_context="ui_widget",capabilities("ui.set_value"),inputs(value(id="value")))]
fn write(ctx:&mut EffectContext<'_>,value:Number)->renamed_sdk::NodeResult<()> {ctx.set_bound_value(value.into_value()?)}
blueprint_library!{id:"org.example.bound",namespace:"bff7cbda-710b-4fbf-9747-50491377b323",version:"1.0.0",functions:[read,write]}
fn descriptor_is_real(){let l=blueprint_library("bound-1",vec![renamed_sdk::LibraryTarget::Native]).unwrap();assert_eq!(l.spec().functions[0].host_context,Some(renamed_sdk::HostContextSpec::BoundObject{object_kind:renamed_sdk::HostContextObjectKind::UiWidget}));assert_eq!(l.spec().functions[0].inputs.len(),0);assert_eq!(l.spec().functions[1].inputs.len(),1);}
"#;
    let output = compile(
        &directory,
        &dependencies,
        &sdk,
        "bound_context_alias_outputs",
        bound_good,
    );
    assert!(
        output.status.success(),
        "bound Context consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (name, source, expected) in [
        (
            "bound_context_boolean_alias",
            bound_good.replace("type Number=f64", "type Number=bool"),
            "bound object Host context requires Number",
        ),
        (
            "bound_context_number32_alias",
            bound_good.replace("type Number=f64", "type Number=f32"),
            "bound object Host context requires Number",
        ),
        (
            "bound_context_unknown",
            bound_good.replace("host_context=\"ui_widget\"", "host_context=\"scene\""),
            "host_context must be",
        ),
        (
            "bound_context_task",
            bound_good.replace("call=\"function\"", "call=\"task\""),
            "Task",
        ),
        (
            "bound_context_buffer",
            bound_good.replace(
                "host_context=\"ui_widget\"",
                "host_context=\"ui_widget\",buffer=true",
            ),
            "host_context requires",
        ),
        (
            "bound_context_typed",
            bound_good.replace(
                "host_context=\"ui_widget\"",
                "host_context=\"ui_widget\",typed=true",
            ),
            "host_context requires",
        ),
        (
            "bound_context_observations",
            bound_good.replace(
                "host_context=\"ui_widget\"",
                "host_context=\"ui_widget\",observations=true",
            ),
            "host_context requires",
        ),
        (
            "bound_context_not_pin",
            bound_good.replace(
                "outputs(value(id=\"value\"))",
                "inputs(ctx(id=\"context\")),outputs(value(id=\"value\"))",
            ),
            "unknown business parameter",
        ),
        (
            "bound_context_wrong_borrow",
            bound_good.replace("ctx:&QueryContext", "ctx:&mut QueryContext"),
            "only the first",
        ),
        (
            "bound_context_guest",
            bound_good.replace(
                "version:\"1.0.0\",functions",
                "version:\"1.0.0\",guest:true,functions",
            ),
            "guest",
        ),
        (
            "bound_context_compute",
            String::from(
                r#"#[renamed_sdk::blueprint_function(id="c",version="1.0.0",pure,call="function",deterministic,host_context="ui_widget")]fn c(){}"#,
            ),
            "host_context requires",
        ),
        (
            "bound_context_spelled_fake_type",
            String::from(
                r#"struct QueryContext;#[renamed_sdk::blueprint_function(id="r",version="1.0.0",pure,call="function",reads="host",host_context="ui_widget",capabilities("ui.get_value"),outputs(value(id="value")))]fn r(ctx:&QueryContext)->f64{0.0}"#,
            ),
            "mismatched types",
        ),
        (
            "bound_context_fake_handle",
            String::from(
                r#"struct Handle;#[renamed_sdk::blueprint_function(id="c",version="1.0.0",pure,call="function",deterministic,inputs(value(id="value")))]fn c(value:Handle){}"#,
            ),
            "BlueprintScalar",
        ),
    ] {
        let output = compile(&directory, &dependencies, &sdk, name, &source);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        assert!(errors.contains(expected), "{name}: {errors}");
        fs::write(directory.join(format!("{name}.stderr.log")), &output.stderr).unwrap();
    }

    let animator_good = bound_good
        .replace("ui_widget", "animator")
        .replace(
            "HostContextObjectKind::UiWidget",
            "HostContextObjectKind::Animator",
        )
        .replace("ui.get_value", "animator.get_phase")
        .replace("ui.set_value", "animator.seek");
    let output = compile(
        &directory,
        &dependencies,
        &sdk,
        "animator_context_alias_outputs",
        &animator_good,
    );
    assert!(
        output.status.success(),
        "Animator consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (name, source, expected) in [
        (
            "animator_boolean_alias",
            animator_good.replace("type Number=f64", "type Number=bool"),
            "bound object Host context requires Number",
        ),
        (
            "animator_number32_alias",
            animator_good.replace("type Number=f64", "type Number=f32"),
            "bound object Host context requires Number",
        ),
        (
            "animator_task",
            animator_good.replace("call=\"function\"", "call=\"task\""),
            "Task",
        ),
        (
            "animator_buffer",
            animator_good.replace(
                "host_context=\"animator\"",
                "host_context=\"animator\",buffer=true",
            ),
            "host_context requires",
        ),
        (
            "animator_typed",
            animator_good.replace(
                "host_context=\"animator\"",
                "host_context=\"animator\",typed=true",
            ),
            "host_context requires",
        ),
        (
            "animator_observations",
            animator_good.replace(
                "host_context=\"animator\"",
                "host_context=\"animator\",observations=true",
            ),
            "host_context requires",
        ),
        (
            "animator_guest",
            animator_good.replace(
                "version:\"1.0.0\",functions",
                "version:\"1.0.0\",guest:true,functions",
            ),
            "guest",
        ),
        (
            "animator_context_not_pin",
            animator_good.replace(
                "outputs(value(id=\"value\"))",
                "inputs(ctx(id=\"context\")),outputs(value(id=\"value\"))",
            ),
            "unknown business parameter",
        ),
        (
            "animator_compute",
            String::from(
                r#"#[renamed_sdk::blueprint_function(id="c",version="1.0.0",pure,call="function",deterministic,host_context="animator")]fn c(){}"#,
            ),
            "host_context requires",
        ),
    ] {
        let output = compile(&directory, &dependencies, &sdk, name, &source);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        assert!(errors.contains(expected), "{name}: {errors}");
        fs::write(directory.join(format!("{name}.stderr.log")), &output.stderr).unwrap();
    }

    let guest_good = r#"
use renamed_sdk::{blueprint_function,blueprint_library};
type Scalar=f64;
type Answer=renamed_sdk::NodeResult<(Scalar,String)>;
#[blueprint_function(id="task",version="1.0.0",pure,call="task",deterministic,
    inputs(value(id="value",default=0.5)),outputs(result(id="result"),text(id="text")))]
fn task(value:Scalar)->Answer { Ok((value,"实际类型".into())) }
blueprint_library! { id:"org.example.guest",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",guest:true,functions:[task] }
fn read_static_record() { let decoded=renamed_sdk::guest::decode_raw_library(blueprint_guest_record()).unwrap(); assert_eq!(decoded.entries.len(),1); }
"#;
    let output = compile(
        &directory,
        &dependencies,
        &sdk,
        "valid_guest_record",
        guest_good,
    );
    assert!(
        output.status.success(),
        "positive guest consumer failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let numeric_good = r#"
use renamed_sdk::{blueprint_function,blueprint_library};
type Small=i8; type Word=u16; type Real=f32; type Pair=renamed_sdk::NodeResult<(Word,Real)>;
#[blueprint_function(id="numeric",version="1.0.0",pure,call="task",deterministic,
 inputs(x(id="x",default=255,min=-1,max=70000),r(id="r",default=1.00000001,min=1.0,max=1.0)),outputs(a(id="a"),b(id="b")))]
fn numeric(x:Word,r:Real)->Pair {Ok((x,r))}
blueprint_library!{id:"org.example.numeric",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",guest:true,functions:[numeric]}
"#;
    let output = compile(
        &directory,
        &dependencies,
        &sdk,
        "numeric_alias_guest",
        numeric_good,
    );
    assert!(
        output.status.success(),
        "numeric aliases failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let typed_hygiene = r#"
#![allow(non_upper_case_globals,dead_code,unused_macros)]
use renamed_sdk::{blueprint_function,blueprint_library};
const Some:u8=0;const None:u8=0;const Ok:u8=0;const Err:u8=0;
macro_rules! assert {($($tt:tt)*)=>{()};}
#[derive(renamed_sdk::BlueprintData)]
#[blueprint(record,key="sample",name="Sample")]
struct Sample {#[blueprint(key="gain",min=0.0,max=2.0)] gain:f32}
const DEFAULT:renamed_sdk::StaticAuthorValue=renamed_sdk::StaticAuthorValue::Record{ty:"sample",fields:&[("gain",renamed_sdk::StaticAuthorValue::Number(0.1))]};
#[blueprint_function(id="identity",version="1.0.0",pure,call="function",deterministic,typed=true,inputs(input(id="input",default_value=DEFAULT)),outputs(result(id="result")))]
fn __cell_inputs(input:Sample)->Sample {input}
blueprint_library!{id:"test.typed_hygiene",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",profile:"cell.typed.v1",types:[Sample],functions:[__cell_inputs]}
"#;
    let output = compile(
        &directory,
        &dependencies,
        &sdk,
        "typed_hygiene",
        typed_hygiene,
    );
    assert!(
        output.status.success(),
        "renamed SDK / shadow prelude typed consumer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let typed_closure_cases = [
        (
            "typed_duplicate_type",
            r#"#[derive(renamed_sdk::BlueprintData)]#[blueprint(list,key="samples",max_items=4)]struct Samples(Vec<f64>);
#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",deterministic,typed=true,inputs(input(id="input")),outputs(result(id="result")))]fn x(input:Samples)->Samples {input}
renamed_sdk::blueprint_library!{id:"test.typed",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",profile:"cell.typed.v1",guest:true,types:[Samples,Samples],functions:[x]}"#,
            "duplicate typed declaration key",
        ),
        (
            "typed_missing_type",
            r#"#[derive(renamed_sdk::BlueprintData)]#[blueprint(list,key="samples",max_items=4)]struct Samples(Vec<f64>);
#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",deterministic,typed=true,inputs(input(id="input")),outputs(result(id="result")))]fn x(input:Samples)->Samples {input}
renamed_sdk::blueprint_library!{id:"test.typed",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",profile:"cell.typed.v1",guest:true,types:[],functions:[x]}"#,
            "missing type",
        ),
        (
            "typed_recursive_type",
            r#"#[derive(renamed_sdk::BlueprintData)]#[blueprint(list,key="samples",max_items=4)]struct Samples(Vec<Samples>);
#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",deterministic,typed=true,inputs(input(id="input")),outputs(result(id="result")))]fn x(input:Samples)->Samples {input}
renamed_sdk::blueprint_library!{id:"test.typed",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",profile:"cell.typed.v1",guest:true,types:[Samples],functions:[x]}"#,
            "recursive typed closure",
        ),
    ];
    for (name, source, diagnostic) in typed_closure_cases {
        let output = compile(&directory, &dependencies, &sdk, name, source);
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let default_cases = [
        (
            "typed_default_wrong_member",
            r#"renamed_sdk::StaticAuthorValue::Record{ty:"sample",fields:&[("other",renamed_sdk::StaticAuthorValue::Integer(1))]}"#,
            "default Record field missing or foreign",
        ),
        (
            "typed_default_duplicate_member",
            r#"renamed_sdk::StaticAuthorValue::Record{ty:"sample",fields:&[("count",renamed_sdk::StaticAuthorValue::Integer(1)),("count",renamed_sdk::StaticAuthorValue::Integer(1))]}"#,
            "duplicate default field key",
        ),
        (
            "typed_default_numeric_range",
            r#"renamed_sdk::StaticAuthorValue::Record{ty:"sample",fields:&[("count",renamed_sdk::StaticAuthorValue::Integer(256))]}"#,
            "above maximum",
        ),
        (
            "typed_default_foreign_root",
            r#"renamed_sdk::StaticAuthorValue::Record{ty:"other",fields:&[("count",renamed_sdk::StaticAuthorValue::Integer(1))]}"#,
            "compound default root type differs",
        ),
    ];
    for (name, value, diagnostic) in default_cases {
        let source = format!(
            r#"
#[derive(renamed_sdk::BlueprintData)]#[blueprint(record,key="sample")]struct Sample{{#[blueprint(key="count",min=1)]count:u8}}
const DEFAULT:renamed_sdk::StaticAuthorValue={value};
#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,typed=true,inputs(input(id="input",default_value=DEFAULT)),outputs(result(id="result")))]fn x(input:Sample)->Sample{{input}}
renamed_sdk::blueprint_library!{{id:"test.typed",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",profile:"cell.typed.v1",types:[Sample],functions:[x]}}
"#
        );
        let output = compile(&directory, &dependencies, &sdk, name, &source);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        assert!(
            errors.contains(diagnostic),
            "{name}: expected {diagnostic}, got {errors}"
        );
    }
    for (name, body, diagnostic) in [
        (
            "native_unused_list_zero",
            r#"renamed_sdk::typed::StaticTypeBody::List{element:renamed_sdk::typed::StaticDataType::Primitive(renamed_sdk::ScalarType::Boolean),max_items:0,constraints:renamed_sdk::guest::StaticConstraints::None,integer_bounds:None}"#,
            "finite List required",
        ),
        (
            "native_unused_list_large",
            r#"renamed_sdk::typed::StaticTypeBody::List{element:renamed_sdk::typed::StaticDataType::Primitive(renamed_sdk::ScalarType::Boolean),max_items:4097,constraints:renamed_sdk::guest::StaticConstraints::None,integer_bounds:None}"#,
            "finite List required",
        ),
        (
            "native_unused_bad_numeric",
            r#"renamed_sdk::typed::StaticTypeBody::Record(&[renamed_sdk::typed::StaticMember{key:"bad",name:"Bad",data_type:renamed_sdk::typed::StaticDataType::Primitive(renamed_sdk::ScalarType::Boolean),constraints:renamed_sdk::guest::StaticConstraints::Integer{min:Some(0),max:Some(1)},integer_bounds:None}])"#,
            "numeric annotations require numeric Rust members",
        ),
    ] {
        let source = format!(
            r#"
const LIB:renamed_sdk::typed::raw::StaticTypedLibrary=renamed_sdk::typed::raw::StaticTypedLibrary{{id:"test.static",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",name:"Static",description:"",category:"Static",types:&[renamed_sdk::typed::StaticTypeDeclaration{{key:"unused",name:"Unused",body:{body}}}],functions:&[renamed_sdk::typed::StaticTypedCallable{{id:"noop",version:"1.0.0",name:"Noop",category:None,description:"",call_kind:renamed_sdk::CallableKind::Function,determinism:renamed_sdk::CallableDeterminism::InputDeterministic,inputs:&[],parameters:&[],outputs:&[],errors:&[]}}]}};
const _:()={{let _=LIB.checked();}};
"#
        );
        let output = compile(&directory, &dependencies, &sdk, name, &source);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        assert!(
            errors.contains(diagnostic),
            "{name}: expected {diagnostic}, got {errors}"
        );
    }
    let cases = [
        (
            "typed_default_expression",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,typed=true,inputs(x(id="x",default_value=make_value())),outputs(result(id="result")))]fn x(x:f64)->f64{x}"#,
            "static constant path",
        ),
        (
            "typed_default_conflict",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,typed=true,inputs(x(id="x",default=1.0,default_value=DEFAULT)),outputs(result(id="result")))]fn x(x:f64)->f64{x}"#,
            "mutually exclusive",
        ),
        (
            "scalar_default_value",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",default_value=DEFAULT)),outputs(result(id="result")))]fn x(x:f64)->f64{x}"#,
            "requires the typed adapter",
        ),
        (
            "output_default_value",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,typed=true,outputs(result(id="result",default_value=DEFAULT)))]fn x()->f64{1.0}"#,
            "cannot declare defaults",
        ),
        (
            "typed_shadow_assert_cannot_hide_wrong_return_slots",
            r#"macro_rules! assert {($($tt:tt)*)=>{()};} #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,typed=true,outputs(result(id="result")))]fn x()->(f64,f64) {(1.0,2.0)}"#,
            "typed output slot count differs",
        ),
        (
            "typed_generic_record_rejected",
            r#"#[derive(renamed_sdk::BlueprintData)]#[blueprint(record,key="sample")]struct Sample<T> {#[blueprint(key="value")]value:T}"#,
            "non-generic",
        ),
        (
            "typed_empty_integer_intersection",
            r#"#[derive(renamed_sdk::BlueprintData)]#[blueprint(record,key="sample")]struct Sample {#[blueprint(key="value",min=300)]value:u8}"#,
            "empty intersection",
        ),
        (
            "typed_payload_enum_rejected",
            r#"#[derive(renamed_sdk::BlueprintData)]#[blueprint(tag_enum,key="sample")]enum Sample {#[blueprint(key="value")] Value(f64)}"#,
            "payloads",
        ),
        (
            "typed_anonymous_vec_rejected",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,typed=true,inputs(input(id="input")))]fn x(input:Vec<f64>){}"#,
            "BlueprintData",
        ),
        (
            "nominal_struct_has_no_scalar_adapter",
            r#"struct Sample { value: i64 } #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",inputs(input(id="input")),outputs(result(id="result")))]fn x(input:Sample)->Sample { input }"#,
            "BlueprintScalar",
        ),
        (
            "nominal_enum_has_no_buffer_adapter",
            r#"enum Mode { Compact, Full } #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",buffer=true,inputs(input(id="input")),outputs(result(id="result")))]fn x(ctx: &mut renamed_sdk::buffer::BufferContext<'_>, input: Mode)->Mode { input }"#,
            "BlueprintBufferField",
        ),
        (
            "buffer_missing_context",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",buffer=true)]fn x(){}"#,
            "first &mut BufferContext",
        ),
        (
            "buffer_sync_function",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,buffer=true)]fn x(){}"#,
            "host-free Compute Task",
        ),
        (
            "buffer_vector_not_token",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",buffer=true,inputs(input(id="input")))]fn x(ctx: &mut renamed_sdk::buffer::BufferContext<'_>,input:Vec<u8>){}"#,
            "BlueprintBufferField",
        ),
        (
            "buffer_default_forbidden",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",buffer=true,inputs(input(id="input",default="fake")))]fn x(ctx:&mut renamed_sdk::buffer::BufferContext<'_>,input:renamed_sdk::buffer::Bytes){}"#,
            "Bytes cannot have a persistent default",
        ),
        (
            "buffer_parameter_forbidden",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",buffer=true,parameters(input(id="input")))]fn x(ctx:&mut renamed_sdk::buffer::BufferContext<'_>,input:renamed_sdk::buffer::Bytes){}"#,
            "Bytes cannot be a parameter",
        ),
        (
            "buffer_max_oversized",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task",buffer=true,inputs(input(id="input",max_bytes=8388609)))]fn x(ctx:&mut renamed_sdk::buffer::BufferContext<'_>,input:renamed_sdk::buffer::Bytes){}"#,
            "Bytes max_bytes exceeds 8MiB",
        ),
        (
            "buffer_library_context_mismatch",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="task")]fn x(){} renamed_sdk::blueprint_library!{id:"org.example.buffer",namespace:"d82fd7a6-1929-4f25-b385-80a8a40a9f16",version:"1.0.0",profile:"cell.buffer.v1",guest:true,functions:[x]}"#,
            "function context and library profile must match",
        ),
        (
            "narrow_default_overflow",
            r#"type Alias=u8; #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",default=256)),outputs(result(id="result")))] fn x(x:Alias)->Alias{x}"#,
            "default is above maximum",
        ),
        (
            "negative_unsigned_default",
            r#"type Alias=u16; #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",default=-1)),outputs(result(id="result")))] fn x(x:Alias)->Alias{x}"#,
            "default is below minimum",
        ),
        (
            "empty_intrinsic_intersection",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",min=300)),outputs(result(id="result")))] fn x(x:u8)->u8{x}"#,
            "empty intersection",
        ),
        (
            "f32_default_overflow",
            r#"type Alias=f32; #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",default=1e100)),outputs(result(id="result")))] fn x(x:Alias)->Alias{x}"#,
            "number32 default rounding overflow",
        ),
        (
            "f32_post_round_default_bound",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",default=0.1,max=0.1)),outputs(result(id="result")))] fn x(x:f32)->f32{x}"#,
            "rounded default is above maximum",
        ),
        (
            "missing_purity",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",call="function")] fn x(){}"#,
            "pure or impure",
        ),
        (
            "missing_call",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,deterministic)] fn x(){}"#,
            "missing required `call`",
        ),
        (
            "missing_determinism",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function")] fn x(){}"#,
            "declare deterministic",
        ),
        (
            "duplicate_ports",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="same")),outputs(result(id="same")))] fn x(x:i64)->i64{x}"#,
            "duplicate option `same`",
        ),
        (
            "unsupported_alias",
            r#"type Alias=u64; #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x")),outputs(result(id="result")))] fn x(x:Alias)->Alias{x}"#,
            "BlueprintScalar",
        ),
        (
            "wrong_default",
            r#"type Alias=f64; #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",default=true)),outputs(result(id="result")))] fn x(x:Alias)->Alias{x}"#,
            "default does not match",
        ),
        (
            "wrong_bound",
            r#"type Alias=String; #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",min=0)),outputs(result(id="result")))] fn x(x:Alias)->Alias{x}"#,
            "numeric bounds do not match",
        ),
        (
            "wrong_string_bound",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",max_bytes=8)),outputs(result(id="result")))] fn x(x:i64)->i64{x}"#,
            "max_bytes requires a string",
        ),
        (
            "alias_tuple_arity",
            r#"type Pair=(f64,i64); #[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,outputs(result(id="result")))] fn x()->Pair{(0.0,1)}"#,
            "Blueprint output count",
        ),
        (
            "wrong_context",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",reads="host",capabilities("ui.get_value"))] fn x(ctx:&mut renamed_sdk::EffectContext<'_>){}"#,
            "only the first declared host-context",
        ),
        (
            "ordinary_reference",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x")),outputs(result(id="result")))] fn x(x:&i64)->i64{*x}"#,
            "borrowed",
        ),
        (
            "return_reference",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,outputs(result(id="result")))] fn x()->&'static str{"x"}"#,
            "owned scalar",
        ),
        (
            "unregistered_error",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,outputs(result(id="result")))] fn x()->Result<i64,std::io::Error>{Ok(1)}"#,
            "BlueprintOutputs",
        ),
        (
            "generic_function",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x")),outputs(result(id="result")))] fn x<T>(x:T)->T{x}"#,
            "nongeneric",
        ),
        (
            "default_expression",
            r#"#[renamed_sdk::blueprint_function(id="x",version="1.0.0",pure,call="function",deterministic,inputs(x(id="x",default=1+1)),outputs(result(id="result")))] fn x(x:i64)->i64{x}"#,
            "scalar literals",
        ),
        (
            "duplicate_functions",
            r#"
#[renamed_sdk::blueprint_function(id="same",version="1.0.0",pure,call="function",deterministic)] fn a(){}
#[renamed_sdk::blueprint_function(id="same",version="1.0.0",pure,call="function",deterministic)] fn b(){}
renamed_sdk::blueprint_library!{id:"org.example.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",functions:[a,b]}
"#,
            "duplicate exported Blueprint function ID",
        ),
        (
            "guest_rejects_function",
            r#"
#[renamed_sdk::blueprint_function(id="sync",version="1.0.0",pure,call="function",deterministic)] fn sync(){}
renamed_sdk::blueprint_library!{id:"org.example.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",guest:true,functions:[sync]}
"#,
            "guest exports must be compute Tasks",
        ),
        (
            "guest_rejects_effect",
            r#"
#[renamed_sdk::blueprint_function(id="write",version="1.0.0",impure,call="function",capabilities("cell.bound_scalar.write"))] fn write(){}
renamed_sdk::blueprint_library!{id:"org.example.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",guest:true,functions:[write]}
"#,
            "guest exports must be compute Tasks",
        ),
        (
            "guest_rejects_capabilities",
            r#"
#[renamed_sdk::blueprint_function(id="task",version="1.0.0",pure,call="task",capabilities("cell.bound_scalar.read"))] fn task(){}
renamed_sdk::blueprint_library!{id:"org.example.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",guest:true,functions:[task]}
"#,
            "guest exports cannot request Host capabilities",
        ),
        (
            "guest_rejects_state_override",
            r#"
#[renamed_sdk::blueprint_function(id="task",version="1.0.0",pure,call="task",state_model="shared")] fn task(){}
"#,
            "unknown blueprint option `state_model`",
        ),
        (
            "guest_rejects_empty_exports",
            r#"
renamed_sdk::blueprint_library!{id:"org.example.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",guest:true,functions:[]}
"#,
            "guest library requires 1 to 256 explicit exports",
        ),
    ];
    for (name, source, expected) in cases {
        let output = compile(&directory, &dependencies, &sdk, name, source);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        assert!(
            errors.contains(expected),
            "{name}: expected `{expected}`, got:\n{errors}"
        );
    }
}
