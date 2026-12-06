//! Device-independent rays through the real host, session, and exported UI.
use super::*;
use crate::{
    ApplicationRun,
    scene::world_ui::{WorldUiPanel, WorldUiPresentation},
};
use cell_3d::{
    asset::{AssetRef, LocalId},
    picking::{PickCamera, PickRay},
    projection::{ProjectedComponentId, ProjectedEntityId, ProjectedUiSurface, SceneProjection},
    ui_surface::{UiSurface, UiSurfaceInstance},
};
use math::{Rect, core::Affine3d};

const EXTENT: [u32; 2] = [480, 160];

fn ray_at(logical: Vec2, panel_x: f64) -> PickRay {
    PickRay {
        origin: [
            panel_x + (f64::from(logical.x) - 240.) / 240.,
            (80. - f64::from(logical.y)) / 240.,
            1.,
        ],
        direction: [0., 0., -1.],
    }
}

fn frame(
    host: &mut RuntimeUiHost,
    run: &mut ApplicationRun<PreparedRunInput>,
    collector: &mut input::UiInputCollector,
    event_ray: impl Fn(&input::UiInputEventKind) -> Option<PickRay>,
    idle: Option<PickRay>,
) -> RuntimeUiInputBatch {
    let input = collector.next_frame_with_delta(None, 0.);
    let rays = input
        .events()
        .iter()
        .map(|event| event_ray(&event.kind))
        .collect::<Vec<_>>();
    host.update_world_ray_frame(run.session_mut(), &input, &rays, idle)
        .unwrap()
}

fn read_text_input<T>(
    host: &RuntimeUiHost,
    owner: OwnerHandle,
    widget: eui::WidgetId,
    read: impl FnOnce(&eui::TextInput) -> T,
) -> T {
    host.scene(owner)
        .unwrap()
        .with_widget(widget, |widget| {
            read(widget.as_any().downcast_ref::<eui::TextInput>().unwrap())
        })
        .unwrap()
}

#[test]
fn shared_planar_displays_route_per_event_rays_capture_and_text_input() {
    use input::{UiInputCommand, UiInputEventKind, UiInputKey};

    let (mut host, mut run, node) = super::gate_tests::fixture();
    let screen = run.root_owner();
    let parent = run.application_owner();
    let asset = host.input.frozen.root;
    let source = host.input.frozen.assets[&asset].source.unwrap();
    let owner = host
        .prepare_instance(run.session_mut(), parent, source, Default::default())
        .unwrap();
    host.begin_world_mount(owner, EXTENT).unwrap();
    run.session_mut().mount_owner(owner, &mut host).unwrap();
    host.end_mount_plan();
    let driver = host.driver_mut(owner).unwrap();
    driver.set_surface_export(None, true).unwrap();
    let size = Vec2::new(EXTENT[0] as f32, EXTENT[1] as f32);
    host.arrange(owner, size).unwrap();
    let driver = host.driver(owner).unwrap();
    let widget = driver.widget_for(node).unwrap();
    let scene = driver.scene();
    let input_bounds = scene.with_widget(widget, |widget| widget.bounds()).unwrap();
    let mut ids = SystemIdGenerator;
    let share = LocalId::new("mirrored-input").unwrap();
    let placements = [-2., 2.].map(|x| ProjectedUiSurface {
        component: ProjectedComponentId::Author(ids.generate()),
        entity: ProjectedEntityId::Author(ids.generate()),
        world: Affine3d::from_scale_rotation_translation([1.; 3], [0., 0., 0., 1.], [x, 0., 0.]),
        section_plane: None,
        surface: UiSurface {
            source: Some(AssetRef {
                asset: asset.asset,
                revision: asset.pinned,
            }),
            logical_size: EXTENT,
            world_width: 2.,
            instance: UiSurfaceInstance::Shared { key: share.clone() },
            ..Default::default()
        },
    });
    let [left, right] = placements.each_ref().map(|panel| panel.component);
    let publish = |host: &mut RuntimeUiHost, left_owner: OwnerHandle| {
        let driver = host.driver(owner).unwrap();
        let output = driver
            .scene()
            .surface_output(driver.surface_owner(None).unwrap())
            .unwrap();
        let panels = placements
            .iter()
            .map(|placement| WorldUiPanel {
                owner: if placement.component == left {
                    left_owner
                } else {
                    owner
                },
                geometry: crate::scene::world_ui::WorldUiPanelGeometry::Surface(
                    placement.surface.geometry().unwrap(),
                ),
                placement: placement.clone(),
                logical: output.rect,
                generation: output.generation,
                hit_revision: output.hit_revision,
            })
            .collect();
        host.world_input()
            .publish(Some(Arc::new(WorldUiPresentation {
                camera: PickCamera {
                    view_projection: [
                        [0.25, 0., 0., 0.],
                        [0., 1., 0., 0.],
                        [0., 0., -1., 0.],
                        [0., 0., 0.5, 1.],
                    ],
                    origin: [0.; 3],
                },
                viewport: Rect::from_min_max(Vec2::ZERO, size),
                projection: SceneProjection {
                    ui_surfaces: placements.to_vec(),
                    ..Default::default()
                },
                panels,
                sources: Vec::new(),
            })));
    };

    let pointer = Vec2::new(
        input_bounds.min.x + 3.,
        (input_bounds.min.y + input_bounds.max.y) * 0.5,
    );
    let on_left = ray_at(pointer, -2.);
    let on_right = ray_at(pointer, 2.);
    let mut collector = input::UiInputCollector::default();
    collector.focus_gained();
    publish(&mut host, owner);
    collector.key_input(UiInputKey::Tab, true, false);
    collector.key_input(UiInputKey::Tab, false, false);
    let tab = frame(&mut host, &mut run, &mut collector, |_| None, None);
    assert_eq!(tab.focused, Some(owner));
    assert!(tab.frames[0].1.navigation_consumed);
    assert_eq!(
        host.driver(owner).unwrap().scene().focused_widget(),
        Some(widget)
    );

    collector.command(UiInputCommand::SelectAll);
    collector.insert_text("typed");
    let typed = frame(&mut host, &mut run, &mut collector, |_| None, None);
    assert_eq!(typed.focused, Some(owner));
    assert_eq!(host.driver(owner).unwrap().get_text(node).unwrap(), "typed");

    publish(&mut host, owner);
    // The canonical move carries a window coordinate outside either UI;
    // the event ray supplies the position used for spatial hit testing.
    collector.pointer_moved(Vec2::splat(-500.));
    collector.primary_pressed();
    let pressed = frame(
        &mut host,
        &mut run,
        &mut collector,
        |_| Some(on_left),
        Some(on_left),
    );
    assert_eq!(pressed.focused, Some(owner));
    assert_eq!(
        host.driver(owner).unwrap().scene().focused_widget(),
        Some(widget)
    );
    assert!(host.world_input.is_captured());
    assert_eq!(host.world_input.active_display(), Some((owner, left)));
    let left_caret = host.world_ui_caret(owner, pointer).unwrap();

    collector.pointer_moved(Vec2::splat(-501.));
    collector.primary_released();
    frame(
        &mut host,
        &mut run,
        &mut collector,
        |kind| match kind {
            UiInputEventKind::PointerMove => Some(on_right),
            // A controller can lose tracking just before sending its release.
            _ => None,
        },
        Some(on_right),
    );
    assert!(!host.world_input.is_captured());
    assert!(!host.canonical_region_capture.contains_key(&owner));
    assert_eq!(host.world_input.active_display(), Some((owner, left)));
    assert_eq!(
        read_text_input(&host, owner, widget, eui::TextInput::selection_range),
        Some(0..5)
    );

    publish(&mut host, owner);

    collector.primary_pressed();
    collector.primary_released();
    frame(
        &mut host,
        &mut run,
        &mut collector,
        |_| Some(on_right),
        Some(on_right),
    );
    assert_eq!(host.world_input.active_display(), Some((owner, right)));
    let right_caret = host.world_ui_caret(owner, pointer).unwrap();
    assert!(((right_caret.x - left_caret.x) - 240.).abs() < 1e-3);
    assert!((right_caret.y - left_caret.y).abs() < 1e-3);
    assert_eq!(
        read_text_input(&host, owner, widget, eui::TextInput::selection_range),
        None
    );
    assert_eq!(
        host.driver(owner).unwrap().scene().focused_widget(),
        Some(widget)
    );

    collector.command(UiInputCommand::SelectAll);
    collector.preedit_text("拼音", Some((0, 6)));
    let ime = frame(&mut host, &mut run, &mut collector, |_| None, None);
    assert_eq!(ime.focused, Some(owner));
    assert_eq!(
        read_text_input(&host, owner, widget, |input| input.preedit().to_owned()),
        "拼音"
    );

    collector.preedit_text("", None);
    collector.insert_text("中文");
    collector.command(UiInputCommand::Paste);
    let pasted = frame(&mut host, &mut run, &mut collector, |_| None, None);
    assert_eq!(host.driver(owner).unwrap().get_text(node).unwrap(), "中文");
    let paste = pasted
        .frames
        .iter()
        .find(|(id, _)| *id == owner)
        .unwrap()
        .1
        .frame
        .clipboard_requests
        .iter()
        .find(|request| request.operation == eui::ClipboardOperation::Paste)
        .unwrap();
    assert!(
        host.complete_clipboard(paste.completion(Ok(Some("粘贴".into()))))
            .unwrap()
    );
    frame(&mut host, &mut run, &mut collector, |_| None, None);
    assert_eq!(
        host.driver(owner).unwrap().get_text(node).unwrap(),
        "中文粘贴"
    );
    assert_eq!(host.driver(screen).unwrap().get_text(node).unwrap(), "seed");
    // One display can outlive a different owner in the last presented frame.
    publish(&mut host, screen);
    let input = host.world_input();
    let hit = input.ray_hit(on_right).unwrap();
    input.press(Some(hit));
    input.retire(screen);
    assert!(input.is_captured());
    assert_eq!(input.active_display(), Some((owner, right)));
    input.release();
    assert!(input.ray_hit(on_left).is_none());
    assert_eq!(input.ray_hit(on_right).unwrap().owner, owner);
    input.retire(owner);
    assert!(input.active_display().is_none());
    run.stop(&mut host);
}
