use quote::quote;

use crate::{
    args::{Call, Effect, FunctionArgs, LibraryArgs},
    expand, signature,
};

fn args(text: &str) -> syn::Result<FunctionArgs> {
    syn::parse_str(text)
}

fn fails(text: &str, expected: &str) {
    let error = match args(text) {
        Ok(_) => panic!("unexpected accepted metadata"),
        Err(error) => error,
    };
    assert!(error.to_string().contains(expected), "{error}");
}

#[test]
fn required_semantics_and_effect_combinations_are_checked() {
    fails(
        r#"id="a",version="1.0.0",call="function""#,
        "pure or impure",
    );
    fails(
        r#"id="a",version="1.0.0",pure,impure,call="function""#,
        "mutually exclusive",
    );
    fails(
        r#"id="a",version="1.0.0",pure,call="function""#,
        "declare deterministic",
    );
    fails(
        r#"id="a",version="1.0.0",pure,call="task",call="task""#,
        "duplicate option",
    );
    fails(
        r#"id="a",version="1.0.0",pure,call="await""#,
        "function or task",
    );
    fails(
        r#"id="a",version="1.0.0",impure,call="function",deterministic"#,
        "cannot declare deterministic",
    );
    fails(
        r#"id="a",version="1.0.0",pure,call="function",reads="host""#,
        "explicit capabilities",
    );
    fails(
        r#"id="a",version="1.0.0",pure,call="function",deterministic,capabilities("ui.get_value")"#,
        "cannot request host",
    );
    fails(
        r#"id="a",version="1.0.0",pure,call="task",magic"#,
        "unknown blueprint option",
    );
}

#[test]
fn literals_defaults_and_constraints_have_strict_diagnostics() {
    let prefix = r#"id="a",version="1.0.0",pure,call="task","#;
    for (field, error) in [
        (
            r#"inputs(x(id="x",default=make_value()))"#,
            "scalar literals",
        ),
        (r#"inputs(x(id="x",default=1u64))"#, "i64, f64"),
        (
            r#"inputs(x(id="x",default=9223372036854775808))"#,
            "exceeds i64",
        ),
        (r#"inputs(x(id="x",default=1e309))"#, "finite"),
        (r#"inputs(x(id="x",min=9,max=1))"#, "minimum exceeds"),
        (r#"inputs(x(id="x",default=0,min=1))"#, "below minimum"),
        (r#"inputs(x(id="x",default=2,max=1))"#, "above maximum"),
        (
            r#"inputs(x(id="x",default="你好",max_bytes=5))"#,
            "exceeds max_bytes",
        ),
        (
            r#"inputs(x(id="x",min=1,max_bytes=5))"#,
            "cannot be combined",
        ),
        (
            r#"outputs(result(id="r",default=0))"#,
            "cannot declare defaults",
        ),
        (
            r#"inputs(x(id="same")),outputs(result(id="same"))"#,
            "duplicate option",
        ),
    ] {
        fails(&format!("{prefix}{field}"), error);
    }
    assert!(
        args(&format!(
            "{prefix}inputs(x(id=\"x\",default=-9223372036854775808))"
        ))
        .is_ok()
    );
}

#[test]
fn host_and_task_metadata_keep_call_and_effect_independent() {
    let query = args(r#"id="read",version="1.0.0",pure,call="function",reads="host",capabilities("ui.get_value")"#).unwrap();
    assert!(matches!(query.effect, Effect::Query));
    assert!(matches!(query.call, Call::Function));
    let task = args(r#"id="compress",version="1.0.0",pure,call="task",deterministic"#).unwrap();
    assert!(matches!(task.effect, Effect::Compute));
    assert!(matches!(task.call, Call::Task));
}

#[test]
fn signatures_require_exact_business_parameter_coverage() {
    let declaration = args(r#"id="a",version="1.0.0",pure,call="function",deterministic,inputs(x(id="input")),outputs(result(id="result"))"#).unwrap();
    for (function, expected) in [
        ("async fn a(x:i64)->i64{x}", "synchronous"),
        ("unsafe fn a(x:i64)->i64{x}", "safe nongeneric"),
        ("fn a<T>(x:T)->T{x}", "nongeneric"),
        ("fn a(&self,x:i64)->i64{x}", "cannot take self"),
        ("fn a(x:&i64)->i64{*x}", "borrowed"),
        ("fn a(y:i64)->i64{y}", "unknown business"),
        ("fn a(x:i64,y:i64)->i64{x+y}", "missing from"),
        ("fn a((x,y):(i64,i64))->i64{x+y}", "simple binding"),
        ("fn a(x:i64)->&'static str{\"x\"}", "owned scalar"),
    ] {
        let item = syn::parse_str(function).unwrap();
        let error = match signature::validate(&declaration, &item) {
            Ok(_) => panic!("unexpected accepted signature"),
            Err(error) => error,
        };
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn context_is_an_explicit_first_borrow_with_matching_effect() {
    let declaration = args(r#"id="read",version="1.0.0",pure,call="function",reads="host",capabilities("ui.get_value"),outputs(value(id="value"))"#).unwrap();
    let valid = syn::parse_quote!(
        fn read(ctx: &QueryContext<'_>) -> f64 {
            1.0
        }
    );
    assert!(signature::validate(&declaration, &valid).unwrap().context);
    let missing = syn::parse_quote!(
        fn read() -> f64 {
            1.0
        }
    );
    assert!(signature::validate(&declaration, &missing).is_err());
    let writing = syn::parse_quote!(
        fn read(ctx: &mut EffectContext<'_>) -> f64 {
            1.0
        }
    );
    assert!(signature::validate(&declaration, &writing).is_err());
}

#[test]
fn library_rejects_bad_identity_and_duplicate_export_paths() {
    for (text, expected) in [
        (
            r#"id:"math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",functions:[]"#,
            "dotted",
        ),
        (
            r#"id:"org.math",namespace:"00000000-0000-0000-0000-000000000000",version:"1.0.0",functions:[]"#,
            "non-nil",
        ),
        (
            r#"id:"org.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"01.0.0",functions:[]"#,
            "major.minor.patch",
        ),
        (
            r#"id:"org.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",functions:[math::lerp,math::lerp]"#,
            "duplicate",
        ),
    ] {
        let error = match syn::parse_str::<LibraryArgs>(text) {
            Ok(_) => panic!("accepted bad library"),
            Err(error) => error,
        };
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn cfg_attr_propagates_existence_without_copying_function_only_attributes() {
    let function = syn::parse_quote!(
        #[cfg_attr(feature = "x", inline, cfg(feature = "y"))]
        #[inline]
        fn value() -> f64 {
            1.0
        }
    );
    let metadata = args(r#"id="value",version="1.0.0",pure,call="function",deterministic,outputs(value(id="value"))"#).unwrap();
    let shape = signature::validate(&metadata, &function).unwrap();
    let tokens = expand::function_with_sdk(metadata, function, shape, quote!(::sdk)).unwrap();
    let parsed: syn::File = syn::parse2(tokens).unwrap();
    for item in parsed.items.iter().skip(1) {
        let attrs = match item {
            syn::Item::Const(item) => &item.attrs,
            syn::Item::Fn(item) => &item.attrs,
            _ => panic!("unexpected generated item"),
        };
        assert!(
            !attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("inline"))
        );
        let conditional = attrs
            .iter()
            .find(|attribute| attribute.path().is_ident("cfg_attr"))
            .unwrap();
        let text = quote!(#conditional).to_string();
        assert!(!text.contains("inline"));
        assert!(text.contains("cfg (feature"));
    }
}

#[test]
fn guest_export_mode_is_explicit_boolean_and_defaults_to_native() {
    let base = r#"id:"org.example.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",functions:[]"#;
    assert!(!syn::parse_str::<LibraryArgs>(base).unwrap().guest);
    assert!(
        syn::parse_str::<LibraryArgs>(&format!("{base},guest:true"))
            .unwrap()
            .guest
    );
    assert!(syn::parse_str::<LibraryArgs>(&format!("{base},guest:\"true\"")).is_err());
    assert!(syn::parse_str::<LibraryArgs>(&format!("{base},guest:true,guest:false")).is_err());
}

#[test]
fn generated_code_parses_for_owned_aliases_multioutput_and_raw_names() {
    let metadata = args(r#"id="type",version="1.0.0",pure,call="function",deterministic,inputs(value(id="value",default=0.5)),outputs(number(id="number"),count(id="count"))"#).unwrap();
    let function = syn::parse_quote!(
        pub fn r#type(value: Alias) -> Answer {
            todo!()
        }
    );
    let shape = signature::validate(&metadata, &function).unwrap();
    let tokens =
        expand::function_with_sdk(metadata, function, shape, quote!(::renamed_sdk)).unwrap();
    syn::parse2::<syn::File>(tokens).unwrap();
    let library = syn::parse_str(r#"id:"org.example.math",namespace:"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",version:"1.0.0",functions:[math::r#type]"#).unwrap();
    syn::parse2::<syn::File>(expand::library_with_sdk(library, quote!(::renamed_sdk)).unwrap())
        .unwrap();
}

#[test]
fn external_host_task_profile_is_explicit_and_keeps_old_guest_abi_separate() {
    let base = r#"id:"org.test.host",namespace:"61927cbb-a97d-4467-9577-fe230e3c92ca",version:"1.0.0",functions:[fold],profile:"cell.host.task.v1""#;
    assert!(syn::parse_str::<LibraryArgs>(base).is_err());
    let parsed = syn::parse_str::<LibraryArgs>(&format!("{base},guest:true")).unwrap();
    assert!(parsed.host_task_profile);
    let generated = expand::library_with_sdk(parsed, quote!(sdk))
        .unwrap()
        .to_string();
    assert!(generated.contains("cell_host_step"));
    assert!(!generated.contains("fn cell_invoke"));
    assert!(generated.contains("new_host_task"));
    assert!(generated.contains("raw.host.task.v1"));
}
