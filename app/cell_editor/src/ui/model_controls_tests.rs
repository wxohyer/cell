// Drives retained widget activations through the same semantic input path as the desktop app.

#[cfg(feature = "pathtrace")]
fn model_control_semantics(node: &eui::SemanticsNode, label: &str) -> Option<eui::SemanticsNode> {
    find_model_control(node, &|n| n.semantics.label.as_deref() == Some(label))
}

#[cfg(feature = "pathtrace")]
fn find_model_control(
    node: &eui::SemanticsNode,
    matches: &impl Fn(&eui::SemanticsNode) -> bool,
) -> Option<eui::SemanticsNode> {
    if matches(node) {
        return Some(node.clone());
    }
    node.children
        .iter()
        .find_map(|child| find_model_control(child, matches))
}

#[cfg(feature = "pathtrace")]
fn model_control(app: &CellEditor, label: &str) -> eui::SemanticsNode {
    let root = app.declarative.runtime().scene().semantics_tree().unwrap();
    model_control_semantics(&root, label).unwrap_or_else(|| panic!("missing control {label}"))
}

#[cfg(feature = "pathtrace")]
fn material_slot_button(app: &CellEditor, material: &str) -> eui::SemanticsNode {
    let root = app.declarative.runtime().scene().semantics_tree().unwrap();
    find_model_control(&root, &|node| {
        node.semantics.role == SemanticsRole::Button
            && node.semantics.label.as_deref().is_some_and(|label| {
                label == material
                    || label
                        .strip_prefix(material)
                        .is_some_and(|rest| rest.starts_with(" · "))
            })
    })
    .unwrap_or_else(|| panic!("missing material slot for {material}"))
}

#[cfg(feature = "pathtrace")]
fn model_tab_containing(node: &eui::SemanticsNode, viewport: WidgetId) -> Option<WidgetId> {
    if node.semantics.role == SemanticsRole::TabList && node.find(viewport).is_some() {
        return Some(node.id);
    }
    node.children
        .iter()
        .find_map(|child| model_tab_containing(child, viewport))
}

#[cfg(feature = "pathtrace")]
fn capture_model_controls(app: &mut CellEditor, filename: &str, description: &str) {
    let Some(dir) = std::env::var_os("CELL_MODEL_CONTROLS_CAPTURE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    assert!(dir.is_absolute(), "capture directory must be absolute");
    std::fs::create_dir_all(&dir).unwrap();
    super::visual_regression::capture_workbench_page_gpu(
        app,
        dir.join(filename).to_str().unwrap(),
        description,
    );
    present(app);
}

#[cfg(feature = "pathtrace")]
#[test]
#[ignore = "requires the imported petrol.glb fixture in CELL_MODEL_HIERARCHY_PROJECT_PATH"]
fn idle_model_installs_environment_on_host_wake() {
    let state = tempfile::tempdir().unwrap();
    let mut app = open_petrol(
        &petrol_project_path(),
        state.path(),
        ProjectAccessMode::ReadOnly,
    );
    open_petrol_model(&mut app);
    let (send, receive) = std::sync::mpsc::channel();
    app.model_controls.set_waker(std::sync::Arc::new(move || {
        let _ = send.send(());
    }));
    let root = app.declarative.runtime().scene().semantics_tree().unwrap();
    let overcast = find_model_control(&root, &|n| {
        n.semantics.role == SemanticsRole::Button
            && n.semantics.label.as_deref() == Some("阴天柔光")
    })
    .unwrap();
    perform(&mut app, overcast.id, SemanticsAction::Activate);
    receive
        .recv_timeout(Duration::from_secs(30))
        .expect("environment worker wake");
    assert!(
        app.service_host_work(),
        "the idle host must request a frame for the new environment"
    );
    assert_eq!(
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .control_state()
            .light,
        3
    );
}

#[cfg(feature = "pathtrace")]
#[test]
#[ignore = "requires the imported petrol.glb fixture in CELL_MODEL_HIERARCHY_PROJECT_PATH"]
fn petrol_camera_controls_follow_the_viewport_and_edit_its_orbit() {
    use eui_components::ImageViewportAction;

    let preferences = tempfile::tempdir().unwrap();
    let mut app = open_petrol(
        &petrol_project_path(),
        preferences.path(),
        ProjectAccessMode::ReadOnly,
    );
    open_petrol_model(&mut app);
    let authority = app.project_controller.image_authority_for_test();
    let activate = |app: &mut CellEditor, name: &str| {
        let node = model_control(app, name);
        perform(app, node.id, SemanticsAction::Activate);
    };
    let values = |app: &mut CellEditor| {
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .control_details()
            .camera
    };
    activate(&mut app, "相机");

    for (label, yaw, pitch) in [("正面", 0., 0.), ("四分之三", 45., 18.), ("右侧", 90., 0.)]
    {
        activate(&mut app, label);
        let camera = values(&mut app);
        assert!(
            (camera[1] - yaw).abs() < 0.01 && (camera[2] - pitch).abs() < 0.01,
            "{camera:?}"
        );
    }

    let number = |app: &CellEditor, name: &str| {
        let root = app.declarative.runtime().scene().semantics_tree().unwrap();
        find_model_control(&root, &|n| {
            n.semantics.role == SemanticsRole::SpinButton
                && n.semantics.label.as_deref() == Some(name)
        })
        .unwrap_or_else(|| panic!("missing camera field {name}"))
    };
    let initial = values(&mut app);
    for (i, (name, new)) in [
        ("垂直视场角（°）", 62.5),
        ("方位角（°）", -22.5),
        ("仰角（°）", 21.5),
        ("观察距离", initial[3] * 1.2),
        ("目标高度", initial[4] + 0.5),
    ]
    .into_iter()
    .enumerate()
    {
        let old = values(&mut app);
        let field = number(&app, name);
        perform(
            &mut app,
            field.id,
            SemanticsAction::SetValue(new.to_string()),
        );
        let camera = values(&mut app);
        for j in 0..5 {
            let expected = if j == i { new } else { old[j] };
            assert!(
                (camera[j] - expected).abs() < 0.001,
                "{name} {j} {camera:?}"
            );
        }
    }

    let viewport = app.editor_documents.active_model_mut().unwrap().viewport;
    let distance_field = number(&app, "观察距离").id;
    for (motion, change) in [
        (
            ImageViewportAction::PrimaryDrag(Vec2::new(64., 35.)),
            [false, true, true, false, false],
        ),
        (
            ImageViewportAction::Wheel(Vec2::new(0., -1000.)),
            [false, false, false, true, false],
        ),
        (
            ImageViewportAction::SecondaryDrag(Vec2::new(0., 18.)),
            [false, false, false, false, true],
        ),
    ] {
        let old = values(&mut app);
        let mut frame = app.update(&Default::default(), SIZE);
        frame.actions.push(motion.to_ui(viewport));
        app.process_frame(frame, SIZE);
        present(&mut app);
        let after = values(&mut app);
        for (i, changed) in change.into_iter().enumerate() {
            assert_eq!(
                (after[i] - old[i]).abs() > 0.001,
                changed,
                "{motion:?}: {after:?}"
            );
        }
    }
    let distance_after_nav = number(&app, "观察距离");
    assert_eq!(distance_after_nav.id, distance_field);
    let displayed: f32 = distance_after_nav.semantics.value.unwrap().parse().unwrap();
    assert!((displayed - values(&mut app)[3]).abs() < 0.001);
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
}

#[cfg(feature = "pathtrace")]
#[test]
#[ignore = "requires the imported petrol.glb fixture in CELL_MODEL_HIERARCHY_PROJECT_PATH"]
fn petrol_animation_controls_select_play_pause_loop_and_change_speed() {
    use asset_preview::model_controls::ControlTab;

    let preferences = tempfile::tempdir().unwrap();
    let mut app = open_petrol(
        &petrol_project_path(),
        preferences.path(),
        ProjectAccessMode::ReadOnly,
    );
    open_petrol_model(&mut app);
    let before = app.project_controller.image_authority_for_test();
    let activate = |app: &mut CellEditor, label: &str| {
        let control = model_control(app, label);
        perform(app, control.id, SemanticsAction::Activate);
        control.id
    };
    let details = |app: &mut CellEditor| {
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .control_details()
    };
    let advance = |app: &mut CellEditor, frames: usize| {
        for _ in 0..frames {
            assert!(
                app.editor_documents
                    .tick_preview_animations(&mut app.declarative, 0.25)
            );
            app.sync_model_controls();
        }
        present(app);
    };

    activate(&mut app, "动画");
    assert_eq!(
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .control_state()
            .tab,
        ControlTab::Animation
    );
    let names = details(&mut app).clips;
    assert_eq!(names.len(), 5);
    for (name, duration) in [
        ("Compression", 2.),
        ("Cycle_720", 8.),
        ("Exhaust", 2.),
        ("Intake", 2.),
        ("Power", 2.),
    ] {
        assert!(names.contains(&(name.into(), duration)));
        model_control(&app, &format!("选择 {name}"));
        model_control(&app, &format!("播放 {name}"));
    }

    activate(&mut app, "选择 Exhaust");
    assert!(!details(&mut app).playing);
    model_control(&app, "0.00 / 2.00 s");
    let play_button = activate(&mut app, "播放 Exhaust");
    advance(&mut app, 2);
    let halfway = details(&mut app).clip_time;
    assert!((0.50..0.60).contains(&halfway), "{halfway}");
    assert_eq!(model_control(&app, "暂停 Exhaust").id, play_button);
    activate(&mut app, "暂停 Exhaust");
    let stopped = details(&mut app).clip_time;
    assert!(
        !app.editor_documents
            .tick_preview_animations(&mut app.declarative, 0.25)
    );
    assert_eq!(details(&mut app).clip_time, stopped);

    let root = app.declarative.runtime().scene().semantics_tree().unwrap();
    let speed = find_model_control(&root, &|node| {
        node.semantics.role == SemanticsRole::ComboBox
            && node.semantics.value.as_deref() == Some("1×")
    })
    .unwrap();
    perform(&mut app, speed.id, SemanticsAction::SetValue("2×".into()));
    assert_eq!(details(&mut app).speed, 2.);
    activate(&mut app, "播放 Exhaust");
    advance(&mut app, 1);
    assert!((0.50..0.60).contains(&(details(&mut app).clip_time - stopped)));
    advance(&mut app, 3);
    assert!(details(&mut app).playing);
    assert!((0.50..0.66).contains(&details(&mut app).clip_time));

    activate(&mut app, "选择 Power");
    assert!(details(&mut app).playing);
    assert!(details(&mut app).clip_time < 0.12);
    activate(&mut app, "循环当前片段");
    assert!(!details(&mut app).looping);
    advance(&mut app, 4);
    assert!(!details(&mut app).playing);
    assert_eq!(details(&mut app).clip_time, 2.);
    model_control(&app, "2.00 / 2.00 s");
    activate(&mut app, "播放 Power");
    assert!(details(&mut app).clip_time < 0.12);
    assert_eq!(app.project_controller.image_authority_for_test(), before);
}

#[cfg(feature = "pathtrace")]
#[test]
#[ignore = "requires the imported petrol.glb fixture in CELL_MODEL_HIERARCHY_PROJECT_PATH"]
fn petrol_material_panel_tracks_the_selected_mesh_and_slot() {
    let preferences = tempfile::tempdir().unwrap();
    let mut app = open_petrol(
        &petrol_project_path(),
        preferences.path(),
        ProjectAccessMode::ReadOnly,
    );
    open_petrol_model(&mut app);
    let before = app.project_controller.image_authority_for_test();
    let select = |app: &mut CellEditor, search: &str, label: &str| {
        let field = app.model_hierarchy.search_id();
        perform(app, field, SemanticsAction::SetValue(search.into()));
        let row = model_control(app, label);
        assert_eq!(row.semantics.role, SemanticsRole::TreeItem);
        perform(app, row.id, SemanticsAction::Activate);
    };

    select(
        &mut app,
        "complete sealed casting",
        "REF_Housing • complete sealed casting",
    );
    let doc = app.editor_documents.active_model_mut().unwrap();
    let details = doc.control_details();
    assert_eq!(details.materials.len(), 3);
    assert_eq!(doc.control_state().material_slot, 0);
    let distinct_versions = details
        .materials
        .iter()
        .filter_map(|slot| slot.version)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(distinct_versions.len(), 3);
    assert!(
        details
            .materials
            .iter()
            .any(|slot| slot.maps.iter().any(|map| map
                .binding
                .as_ref()
                .is_some_and(|binding| binding.version.is_some())))
    );
    let (_, slot, _) = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(asset, _, _)| Some(*asset) == details.materials[1].asset)
        .expect("second material slot must reference an imported asset");
    let target = material_slot_button(&app, &slot);
    perform(&mut app, target.id, SemanticsAction::Activate);
    assert_eq!(
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .control_state()
            .material_slot,
        1
    );

    select(&mut app, "rear bearing insert", "Cam • rear bearing insert");
    let doc = app.editor_documents.active_model_mut().unwrap();
    assert_eq!(doc.control_state().material_slot, 0);
    let other_slots = doc.control_details().materials;
    assert_eq!(other_slots.len(), 1);
    assert!(
        other_slots[0]
            .version
            .is_some_and(|version| !distinct_versions.contains(&version))
    );

    select(&mut app, "MECH_Cam_Exhaust", "MECH_Cam_Exhaust");
    assert!(
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .control_details()
            .materials
            .is_empty()
    );
    assert_eq!(app.project_controller.image_authority_for_test(), before);
}

#[cfg(feature = "pathtrace")]
#[test]
#[ignore = "opens a writable copy of the petrol.glb fixture in CELL_MODEL_HIERARCHY_PROJECT_PATH"]
fn model_controls_existing_petrol_project_preserve_authority() {
    use asset_preview::model_controls::ControlTab;

    let qa = tempfile::tempdir().unwrap();
    let project = qa.path().join("PetrolControlsQA.cell");
    super::application_run_project_concurrency_tests::copy_project(
        &petrol_project_path(),
        &project,
    )
    .unwrap();
    let mut app = open_petrol(
        &project,
        &qa.path().join("preferences"),
        ProjectAccessMode::Writable,
    );
    assert!(app.project_controller.has_project_write_access());
    let session = app.project_controller.automation_session().unwrap();
    assert!(!session.has_unsaved_author_changes().unwrap());
    let authority = app.project_controller.image_authority_for_test();
    open_petrol_model(&mut app);

    let tabs = model_control(&app, "模型控制页");
    assert_eq!(
        tabs.children
            .iter()
            .map(|tab| tab.semantics.label.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["光追", "灯光", "材质", "展台", "相机", "动画"]
    );
    model_control(&app, "灯光环境");
    capture_model_controls(
        &mut app,
        "petrol-lighting",
        "Imported petrol model with four viewport mode icons and six dock tabs.",
    );
    for (label, section, expected) in [
        ("光追", "光追参数", ControlTab::Ray),
        ("材质", "网格材质", ControlTab::Material),
        ("展台", "模型展台", ControlTab::Stage),
        ("相机", "相机参数", ControlTab::Camera),
        ("动画", "动画片段", ControlTab::Animation),
        ("灯光", "灯光环境", ControlTab::Light),
    ] {
        let tab = model_control_semantics(&tabs, label).unwrap();
        assert!(
            tab.enabled,
            "{label} must be available for an imported Model"
        );
        perform(&mut app, tab.id, SemanticsAction::Activate);
        model_control(&app, section);
        assert_eq!(
            app.editor_documents
                .active_model_mut()
                .unwrap()
                .control_state()
                .tab,
            expected
        );
    }

    let search = app.model_hierarchy.search_id();
    perform(
        &mut app,
        search,
        SemanticsAction::SetValue("compression ring.001".into()),
    );
    let leaf = model_control(&app, "Piston • compression ring.001");
    assert_eq!(leaf.semantics.role, SemanticsRole::TreeItem);
    perform(&mut app, leaf.id, SemanticsAction::Activate);
    model_control(&app, "网格材质");
    assert_eq!(
        material_slot_button(&app, "M09_Oxidized_Steel")
            .semantics
            .role,
        SemanticsRole::Button
    );

    capture_model_controls(
        &mut app,
        "petrol-material",
        "Piston mesh selected in the hierarchy and displaying M09_Oxidized_Steel.",
    );

    app.apply_global_rendering_preferences(&crate::global_preferences::GlobalPreferences {
        model_preview_ray_tracing: true,
        ..Default::default()
    });
    present(&mut app);
    let modes = model_control(&app, "视口显示模式");
    let viewport = app.editor_documents.active_model_mut().unwrap().viewport;
    let scene = app.declarative.runtime().scene();
    let semantics = scene.semantics_tree().unwrap();
    let tab_id = model_tab_containing(&semantics, viewport).expect("Model document tab");
    let tab = semantics.find(tab_id).unwrap();
    for label in ["适应", "复位", "更多", "播放", "循环"] {
        assert!(
            model_control_semantics(tab, label).is_none(),
            "the legacy viewport transport must not expose {label}"
        );
    }
    let content = scene
        .with_widget(tab_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::TabView>()
                .unwrap()
                .content_bounds()
        })
        .unwrap();
    let viewport_bounds = scene
        .with_widget(viewport, |widget| widget.bounds())
        .unwrap();
    let modes_bounds = scene
        .with_widget(modes.id, |widget| widget.bounds())
        .unwrap();
    assert_eq!(viewport_bounds.min.x, content.min.x);
    assert_eq!(viewport_bounds.max, content.max);
    assert!(modes_bounds.min.y >= content.min.y);
    assert!(modes_bounds.max.y <= viewport_bounds.min.y);
    assert_eq!(modes.children.len(), 4);
    app.declarative
        .runtime()
        .scene()
        .with_widget(modes.id, |widget| {
            let segmented = widget
                .as_any()
                .downcast_ref::<eui::SegmentedControl>()
                .unwrap();
            for (item, icon) in segmented.segments().iter().zip([
                "cell/editor/view-wire",
                "cell/editor/view-clay",
                "cell/editor/view-material",
                "cell/editor/view-trace",
            ]) {
                assert_eq!(item.icon, Some(eui::IconRef::from_static(icon)));
            }
        })
        .unwrap();
    for (segment, (label, expected)) in modes.children.iter().zip([
        ("线框", "wire"),
        ("白膜", "clay"),
        ("材质", "material"),
        ("光追", "trace"),
    ]) {
        assert_eq!(segment.semantics.role, SemanticsRole::RadioButton);
        assert_eq!(segment.semantics.label.as_deref(), Some(label));
        assert!(segment.enabled);
        perform(&mut app, segment.id, SemanticsAction::Activate);
        let document = app.editor_documents.active_model_mut().unwrap();
        assert_eq!(document.viewport_mode(), expected);
        let details = document.control_details();
        assert_eq!(details.trace_preview, expected == "trace");
        if expected == "trace" {
            assert_eq!(document.control_state().tab, ControlTab::Ray);
            assert_eq!(
                details.trace_progress.0, 0,
                "the test has not encoded a trace frame"
            );
            assert!(!details.trace_status.is_empty());
            assert_ne!(details.trace_status, "在视口选择“光追”开始采样");
        }
        assert_eq!(
            semantic_node(&app, segment.id).unwrap().semantics.checked,
            Some(eui::CheckedState::True)
        );
    }
    let material = model_control_semantics(&modes, "材质").unwrap();
    perform(&mut app, material.id, SemanticsAction::Activate);
    let document = app.editor_documents.active_model_mut().unwrap();
    assert_eq!(document.viewport_mode(), "material");
    let details = document.control_details();
    assert!(!details.trace_preview);
    assert_eq!(details.trace_progress.0, 0);
    assert_eq!(details.trace_status, "在视口选择“光追”开始采样");
    assert_eq!(
        semantic_node(&app, material.id).unwrap().semantics.checked,
        Some(eui::CheckedState::True)
    );
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
    assert!(!session.has_unsaved_author_changes().unwrap());
    assert!(!app.project_controller.has_pending_author_operation());
    assert!(!app.project_controller.has_pending_publication());
}
