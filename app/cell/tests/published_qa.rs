//! Independent execution oracle. The package is produced by the real saved
//! Project publication test, never synthesized here and never compiled here.
#![cfg(not(target_arch = "wasm32"))]
use std::{collections::BTreeSet, path::PathBuf, time::Duration};

#[test]
#[ignore = "requires CELL_PLAYER_SHARED_UI_PACKAGE from the saved Project publisher QA"]
fn published_shared_library_and_constructor_values_execute_through_real_player() {
    let path = PathBuf::from(
        std::env::var_os("CELL_PLAYER_SHARED_UI_PACKAGE")
            .expect("set actual saved publisher QA package"),
    );
    assert!(path.is_absolute());
    let package = cell::package::open_file(&path, "", &cell::native::capabilities()).unwrap();
    let expected_content = std::env::var("CELL_PLAYER_SHARED_UI_CONTENT_ID")
        .expect("set expected content_id from the publisher report");
    assert_eq!(package.manifest.content_id.to_string(), expected_content);
    package.verify_all().unwrap();
    let source_records = package
        .manifest
        .resources
        .iter()
        .filter(|record| record.kind == "blueprint_library")
        .collect::<Vec<_>>();
    assert_eq!(source_records.len(), 1);
    let library = source_records[0].key.asset.into_raw();
    let mut registry = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut registry).unwrap();
    let input = pollster::block_on(package.prepare_player(
        &registry,
        cell::prepare::ExecutionPolicy {
            allow_external_functions: false,
        },
    ))
    .unwrap();
    assert_eq!(
        input.programs.len(),
        2,
        "two distinct UI endpoints have behavior"
    );
    assert!(
        input
            .programs
            .values()
            .all(|program| program.owner.resource == library)
    );
    let mut programs = input.programs.values();
    assert!(
        std::sync::Arc::ptr_eq(programs.next().unwrap(), programs.next().unwrap()),
        "loader shares the single physical code payload"
    );
    assert_eq!(input.constructor_overrides.len(), 3);
    let ui = cell_player::ui::host::RuntimeUiHost::new(
        input.clone(),
        registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host =
        cell_player::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui)
            .unwrap();
    let mut run = cell_player::ApplicationRun::start(input, &mut host).unwrap();
    let mut driver = cell_player::functions::diagnostics::LibraryAdvanceDriver::default();
    for _ in 0..32 {
        driver.begin_frame();
        run.drive_frame(
            &mut host,
            Duration::from_millis(16),
            Default::default(),
            driver.work_epoch(),
        )
        .unwrap();
        driver.end_frame();
    }
    assert!(
        run.observe().diagnostics.is_empty(),
        "{:?}",
        run.observe().diagnostics
    );
    let mut values = Vec::new();
    let mut endpoints = BTreeSet::new();
    let mut code_sources = BTreeSet::new();
    for owner in run.session().observe_owners() {
        for instance in owner.instances {
            let observation = run.session().observe_instance(instance).unwrap();
            for public in run.session().observe_public_interfaces(instance).unwrap() {
                if let Some(blueprint::Value::Float(value)) = public.property {
                    values.push(value);
                    let endpoint = public
                        .endpoint_source
                        .expect("instance property has exact host source");
                    endpoints.insert(endpoint.resource);
                    assert_eq!(observation.source.resource, library);
                    assert_ne!(
                        observation.source.resource, endpoint.resource,
                        "shared code source is not the host endpoint"
                    );
                    code_sources
                        .insert((observation.source.resource, observation.source.definition));
                }
            }
        }
    }
    values.sort_by(f64::total_cmp);
    // Saved fixture authors 5 and 11 for two instances of A and leaves B at 0.
    // The sole actual ui.mount handler adds one to each installed instance.
    assert_eq!(values, vec![1., 6., 12.]);
    assert_eq!(endpoints.len(), 2);
    assert_eq!(code_sources.len(), 1);
    let ready = host.take_outputs();
    assert_eq!(
        ready
            .iter()
            .filter(|output| output.text == "SHARED_UI_READY")
            .count(),
        3
    );
    for output in &ready {
        assert_eq!(output.source.owner.resource, library);
        assert!(endpoints.contains(&output.host_source.resource));
    }
    run.stop(&mut host);
    assert!(run.session().observe_owners().is_empty());
    let closed = host.take_outputs();
    assert_eq!(
        closed
            .iter()
            .filter(|output| output.text == "SHARED_UI_CLOSED")
            .count(),
        3
    );
    for output in &closed {
        assert_eq!(output.source.owner.resource, library);
        assert!(endpoints.contains(&output.host_source.resource));
    }
}

#[test]
#[ignore = "requires CELL_PLAYER_LARGE_SOURCE_PACKAGE from the real 40 MiB saved publisher QA"]
fn published_large_raw_source_assembles_through_the_actual_native_loader() {
    let path = PathBuf::from(
        std::env::var_os("CELL_PLAYER_LARGE_SOURCE_PACKAGE")
            .expect("set real large raw publisher package"),
    );
    assert!(path.is_absolute());
    let package = cell::package::open_file(&path, "", &cell::native::capabilities()).unwrap();
    assert_eq!(
        package.manifest.content_id.to_string(),
        std::env::var("CELL_PLAYER_LARGE_SOURCE_CONTENT_ID")
            .expect("set expected publisher content_id")
    );
    let source = package
        .resources
        .values()
        .find(|resource| resource.record.kind == "binary")
        .unwrap();
    let bytes = source
        .raw_source
        .as_ref()
        .expect("actual loader assembled the source");
    assert_eq!(bytes.len(), 40 * 1024 * 1024);
    assert_eq!(bytes[17 * 1024 * 1024], 19);
    assert_eq!(bytes[39 * 1024 * 1024], 23);
    package.verify_all().unwrap();
}

#[cfg(unix)]
#[test]
#[ignore = "requires actual external-call publisher package and build-pinned installed helper"]
fn published_external_task_executes_in_the_verified_helper_and_retires_its_grant() {
    use std::{sync::Arc, time::Instant};
    let path = PathBuf::from(
        std::env::var_os("CELL_PLAYER_EXTERNAL_CALL_PACKAGE")
            .expect("set real Saved Project external-call.cellapp"),
    );
    assert!(path.is_absolute());
    let package = cell::package::open_file(&path, "", &cell::native::capabilities()).unwrap();
    assert_eq!(
        package.manifest.content_id.to_string(),
        std::env::var("CELL_PLAYER_EXTERNAL_CALL_CONTENT_ID")
            .expect("set expected content_id from the publisher report")
    );
    package.verify_all().unwrap();
    let mut registry = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut registry).unwrap();
    let denied = pollster::block_on(package.prepare_player(&registry, Default::default()));
    assert!(matches!(denied, Err(error) if error.contains("未授权外部函数执行")));
    let mut input = pollster::block_on(package.prepare_player(
        &registry,
        cell::prepare::ExecutionPolicy {
            allow_external_functions: true,
        },
    ))
    .unwrap();
    assert_eq!(input.function_libraries.implementations.len(), 1);
    let implementation = &input.function_libraries.implementations[0];
    assert_eq!(
        implementation.entry.reference.identity.function_id,
        "concat"
    );
    let grant = implementation.grant.clone();
    let lease = input.installation.clone().unwrap();
    assert!(grant.is_active());
    assert!(lease.is_active());
    assert_eq!(lease.content_id(), *package.manifest.content_id.as_bytes());
    // Exactly the production fixed-layout provider: the expected SHA is baked
    // into this test executable by the trusted build, never read or approved
    // from package/environment bytes at runtime.
    let executable = std::env::current_exe().unwrap();
    let helper = cell_player::platform::helper::plan_at(
        &executable,
        option_env!("CELL_FUNCTION_HELPER_SHA256"),
        cell_player::platform::helper::POLICY_VERSION,
    )
    .expect("install the same build-pinned helper alongside the test executable");
    Arc::get_mut(&mut input).unwrap().native_helper = Some(Arc::new(move || Ok(helper.clone())));
    let ui = cell_player::ui::host::RuntimeUiHost::new(
        input.clone(),
        registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host =
        cell_player::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui)
            .unwrap();
    let mut run = cell_player::ApplicationRun::start(input.clone(), &mut host).unwrap();
    let mut driver = cell_player::functions::diagnostics::LibraryAdvanceDriver::default();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut outputs = Vec::new();
    loop {
        assert!(
            Instant::now() < deadline,
            "real helper produced no accepted completion"
        );
        driver.begin_frame();
        run.drive_frame(
            &mut host,
            Duration::from_millis(4),
            Default::default(),
            driver.work_epoch(),
        )
        .unwrap();
        driver.end_frame();
        outputs.extend(host.take_outputs());
        assert!(
            run.observe().diagnostics.is_empty(),
            "{:?}",
            run.observe().diagnostics
        );
        if outputs
            .iter()
            .any(|output| output.text == "已发布 Cell：真实外部函数🦀")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(outputs.len(), 1, "completion is accepted exactly once");
    assert_eq!(host.pending_len(), 0);
    assert!(grant.is_active());
    assert!(lease.is_active());
    run.stop(&mut host);
    assert!(run.session().observe_owners().is_empty());
    assert!(
        !grant.is_active(),
        "stop retires every clone of the installed grant"
    );
    assert!(!lease.is_active());
    assert!(input.validate_installation().is_err());
    assert!(cell_player::ApplicationRun::start(input, &mut host).is_err());
}
