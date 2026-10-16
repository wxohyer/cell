//! Selection projects through author identity, while hover remains passive input state.
use super::*;
use cell_3d::projection::{PrimitiveKey, ProjectedComponentId, ProjectedEntity, StaticDraw};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use input::{UiInputCollector, UiInputKey};
use math::core::Affine3d;

struct Fixture {
    projection: SceneProjection,
    first: SceneEntityId,
    second: SceneEntityId,
    child: SceneEntityId,
    first_prefab_leaf: ProjectedEntityId,
    second_prefab_leaf: ProjectedEntityId,
}

fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(7300);
    let first = ids.generate();
    let second = ids.generate();
    let child = ids.generate();
    let prefab_root = ids.generate();
    let prefab_leaf = ids.generate();
    let renderer_component = ids.generate();
    let first_instance = ids.generate();
    let second_instance = ids.generate();
    let model = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let local = |value| LocalId::new(value).unwrap();
    let prefab = |instance, entity| ProjectedEntityId::Prefab { instance, entity };
    let first_prefab_root = prefab(first_instance, prefab_root);
    let first_prefab_leaf = prefab(first_instance, prefab_leaf);
    let second_prefab_root = prefab(second_instance, prefab_root);
    let second_prefab_leaf = prefab(second_instance, prefab_leaf);
    let mut projection = SceneProjection::default();
    for (entity, parent) in [
        (ProjectedEntityId::Author(first), None),
        (ProjectedEntityId::Author(second), None),
        (
            ProjectedEntityId::Author(child),
            Some(ProjectedEntityId::Author(first)),
        ),
        (first_prefab_root, Some(ProjectedEntityId::Author(first))),
        (first_prefab_leaf, Some(first_prefab_root)),
        (second_prefab_root, Some(ProjectedEntityId::Author(second))),
        (second_prefab_leaf, Some(second_prefab_root)),
    ] {
        projection.entities.push(ProjectedEntity {
            id: entity,
            parent,
            name: String::new(),
            world: Affine3d::IDENTITY,
            active: true,
        });
    }
    // Two Prefab placements share the exact Model revision, primitive, node and source component.
    // Their DrawIdentity differs only in the instance owning that source component.
    for (instance, entity) in [
        (first_instance, first_prefab_leaf),
        (second_instance, second_prefab_leaf),
    ] {
        for primitive in ["body", "trim"] {
            projection.draws.push(StaticDraw {
                section_plane: None,
                id: DrawIdentity {
                    component: ProjectedComponentId::Prefab {
                        instance,
                        component: renderer_component,
                    },
                    node: local("mesh-node"),
                    primitive: local(primitive),
                },
                entity,
                geometry: PrimitiveKey {
                    model,
                    primitive: local(primitive),
                }
                .into(),
                world: Affine3d::IDENTITY,
                material: None,
                cast_shadows: true,
                receive_shadows: true,
                skin_palette: None,
            });
        }
    }
    let mut child_draw = projection.draws[0].clone();
    child_draw.entity = ProjectedEntityId::Author(child);
    child_draw.id.component = ProjectedComponentId::Author(ids.generate());
    projection.draws.push(child_draw);
    Fixture {
        projection,
        first,
        second,
        child,
        first_prefab_leaf,
        second_prefab_leaf,
    }
}

#[test]
fn prefab_highlight_includes_whole_selected_subtree_without_shared_model_leakage() {
    let f = fixture();
    assert_eq!(
        f.projection.draws[0].geometry,
        f.projection.draws[2].geometry
    );
    assert_eq!(
        author_owner(&f.projection, f.first_prefab_leaf),
        Some(f.first)
    );
    assert_eq!(
        author_owner(&f.projection, f.second_prefab_leaf),
        Some(f.second)
    );

    let highlighted = highlight_draws(&f.projection, Some(f.first), None);
    assert_eq!(highlighted.len(), 3);
    for index in [0, 1, 4] {
        assert_eq!(
            highlighted[&f.projection.draws[index].id],
            SceneHighlight::Selected
        );
    }
    for draw in &f.projection.draws[2..4] {
        assert!(!highlighted.contains_key(&draw.id));
    }

    let child_only = highlight_draws(&f.projection, Some(f.child), None);
    assert_eq!(child_only.len(), 1);
    assert_eq!(
        child_only[&f.projection.draws[4].id],
        SceneHighlight::Selected
    );
}

#[test]
fn selected_outline_wins_hover_overlap_and_other_instance_keeps_hover_style() {
    let f = fixture();
    let selected = highlight_draws(&f.projection, Some(f.first), None);
    assert_eq!(
        highlight_draws(&f.projection, Some(f.first), Some(f.first)),
        selected
    );
    assert_eq!(
        highlight_draws(&f.projection, Some(f.first), Some(f.child)),
        selected
    );

    let both = highlight_draws(&f.projection, Some(f.first), Some(f.second));
    assert_eq!(both.len(), 5);
    for index in [0, 1, 4] {
        assert_eq!(
            both[&f.projection.draws[index].id],
            SceneHighlight::Selected
        );
    }
    for index in [2, 3] {
        assert_eq!(both[&f.projection.draws[index].id], SceneHighlight::Hovered);
    }
    assert!(highlight_draws(&f.projection, None, None).is_empty());
}

#[test]
fn malformed_prefab_parent_chain_cannot_select_an_unrelated_author() {
    let mut f = fixture();
    let leaf = f
        .projection
        .entities
        .iter_mut()
        .find(|e| e.id == f.first_prefab_leaf)
        .unwrap();
    leaf.parent = Some(f.first_prefab_leaf);
    assert_eq!(author_owner(&f.projection, f.first_prefab_leaf), None);
    let selected = highlight_draws(&f.projection, Some(f.first), None);
    assert_eq!(selected.len(), 1, "only the reachable author child remains");
    assert_eq!(
        author_owner(&f.projection, f.second_prefab_leaf),
        Some(f.second)
    );
}

fn probe(input: &mut UiInputCollector, focused: bool) -> Option<Vec2> {
    editor_ui_shared::input_intent::scene_hover_probe(
        &input.next_frame_with_delta(None, 0.),
        focused,
    )
}

#[test]
fn hover_probe_leaves_and_cancels_without_latching_stale_pointer_positions() {
    let mut input = UiInputCollector::default();
    let point = Vec2::new(250., 180.);
    input.pointer_moved(point);
    assert_eq!(probe(&mut input, true), Some(point));
    assert_eq!(
        probe(&mut input, true),
        Some(point),
        "stationary hover persists"
    );
    input.pointer_left();
    assert_eq!(probe(&mut input, true), None);
    assert_eq!(probe(&mut input, true), None);
    input.pointer_moved(point);
    input.key_input(UiInputKey::Escape, true, false);
    assert_eq!(probe(&mut input, true), None);
    input.key_input(UiInputKey::Escape, false, false);
    input.pointer_moved(point);
    assert_eq!(probe(&mut input, true), Some(point));
    input.focus_lost();
    assert_eq!(probe(&mut input, true), None);
    input.pointer_moved(point);
    assert_eq!(
        probe(&mut input, false),
        None,
        "host focus state survives frame boundary"
    );
    input.focus_gained();
    assert_eq!(probe(&mut input, true), Some(point));
}

#[test]
fn hover_probe_is_suppressed_through_primary_and_secondary_gestures() {
    let mut input = UiInputCollector::default();
    let point = Vec2::new(250., 180.);
    input.pointer_moved(point);
    input.primary_pressed();
    assert_eq!(probe(&mut input, true), None);
    assert_eq!(probe(&mut input, true), None);
    input.primary_released();
    assert_eq!(probe(&mut input, true), Some(point));
    input.secondary_pressed();
    input.pointer_moved(point + Vec2::new(20., 10.));
    assert_eq!(probe(&mut input, true), None);
    assert_eq!(probe(&mut input, true), None);
    input.secondary_released();
    assert_eq!(probe(&mut input, true), Some(point + Vec2::new(20., 10.)));
}
