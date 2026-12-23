//! Bounded immutable mesh projections. Input, widgets, Run time and image pixels remain elsewhere.
use blueprint::{OwnerHandle, RunId, ScreenMessage};
use cell_graphics::paint_image::ExternalImageId;
use cell_player::ui::host::RuntimeUiRenderable;
use eui::{FontAtlas, SharedUiMesh, TextureVersion, UiFrame, UiTextureAtlas};
use math::{Color32, Rect, Vec2};
use std::sync::Arc;
use web_time::Instant;

pub(super) struct RegionPart {
    pub identity: Option<RuntimeUiRenderable>,
    pub bounds: Rect,
    pub frame: UiFrame,
}

#[derive(Clone)]
struct MeshIdentity(SharedUiMesh);
impl PartialEq for MeshIdentity {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, PartialEq)]
struct SurfaceKey {
    run: Option<RunId>,
    size: Vec2,
    scale: f32,
    font: TextureVersion,
    images: TextureVersion,
}
impl SurfaceKey {
    fn new(
        run: Option<RunId>,
        size: Vec2,
        scale: f32,
        font: &FontAtlas,
        images: &UiTextureAtlas,
    ) -> Option<Self> {
        (finite(size) && size.x >= 0. && size.y >= 0. && scale.is_finite() && scale > 0.).then(
            || Self {
                run,
                size,
                scale,
                font: font.texture_version(),
                images: images.texture_version(),
            },
        )
    }
    fn refresh_atlases(&mut self, font: &FontAtlas, images: &UiTextureAtlas) {
        self.font = font.texture_version();
        self.images = images.texture_version();
    }
}

#[derive(Clone)]
struct PartKey {
    identity: RuntimeUiRenderable,
    bounds: Rect,
    mesh: MeshIdentity,
    overlay: Option<MeshIdentity>,
}
impl PartialEq for PartKey {
    fn eq(&self, other: &Self) -> bool {
        self.identity.owner == other.identity.owner
            && self.identity.asset == other.identity.asset
            && self.identity.root == other.identity.root
            && self.identity.region == other.identity.region
            && self.identity.mount_generation == other.identity.mount_generation
            && self.bounds == other.bounds
            && self.mesh == other.mesh
            && self.overlay == other.overlay
    }
}

#[derive(Clone, PartialEq)]
struct RegionKey {
    surface: SurfaceKey,
    parts: Vec<PartKey>,
}
impl RegionKey {
    fn new(surface: Option<SurfaceKey>, parts: &[RegionPart]) -> Option<Self> {
        let surface = surface?;
        let run = surface.run?;
        let parts = parts
            .iter()
            .map(|part| {
                let identity = part.identity.as_ref()?;
                (identity.owner.run == run && valid_bounds(part.bounds)).then(|| PartKey {
                    identity: identity.clone(),
                    bounds: part.bounds,
                    mesh: MeshIdentity(part.frame.mesh.clone()),
                    overlay: part.frame.overlay_mesh.clone().map(MeshIdentity),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { surface, parts })
    }
}

#[derive(Clone, PartialEq)]
struct ShellKey {
    surface: SurfaceKey,
    base: MeshIdentity,
    overlay: Option<MeshIdentity>,
    scene: Option<(OwnerHandle, ExternalImageId)>,
    outputs: u64,
    diagnostics: (u64, usize),
}

/// One last region composition, one last shell composition, and the last emitted mesh identity.
/// Keeping strong Arc keys prevents allocator address reuse from becoming a false cache hit.
#[derive(Default)]
pub(super) struct CompositionCaches {
    regions: Option<(RegionKey, SharedUiMesh)>,
    shell: Option<(ShellKey, SharedUiMesh)>,
    last_output: Option<(SharedUiMesh, Option<SharedUiMesh>)>,
}
impl CompositionCaches {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn clear_regions(&mut self) {
        self.regions = None;
    }

    pub fn regions(
        &mut self,
        parts: Vec<RegionPart>,
        run: Option<RunId>,
        size: Vec2,
        scale: f32,
        font: &mut FontAtlas,
        images: &UiTextureAtlas,
    ) -> UiFrame {
        let key = RegionKey::new(SurfaceKey::new(run, size, scale, font, images), &parts);
        let reused = key.as_ref().and_then(|key| {
            self.regions
                .as_ref()
                .filter(|(previous, _)| previous == key && font.last_error().is_none())
                .map(|(_, mesh)| mesh.clone())
        });
        let mut combined = UiFrame::default();
        if let Some(mesh) = reused {
            combined.mesh = mesh;
        } else {
            self.regions = None;
            let mut renderer = eui::Renderer::new(font, Some(images));
            let mut complete = true;
            for part in &parts {
                if let Err(error) = renderer.draw_mesh_translated_clipped(
                    &part.frame.mesh,
                    part.bounds,
                    part.bounds.min,
                ) {
                    eprintln!("Cell UI frame will refresh: {error:?}");
                    complete = false;
                }
                if let Some(overlay) = &part.frame.overlay_mesh {
                    if let Err(error) =
                        renderer.draw_mesh_translated_clipped(overlay, part.bounds, part.bounds.min)
                    {
                        eprintln!("Cell UI overlay frame will refresh: {error:?}");
                        complete = false;
                    }
                }
            }
            combined.mesh = Arc::new(renderer.into_mesh());
            combined.mesh_changed = true;
            if complete && font.last_error().is_none() {
                if let Some(mut key) = key {
                    key.surface.refresh_atlases(font, images);
                    self.regions = Some((key, combined.mesh.clone()));
                }
            }
        }
        // These outputs belong to this turn even on a geometry cache hit. Never retain/replay a UiFrame.
        for part in parts {
            merge_outputs(&mut combined, part.frame);
        }
        combined
    }

    pub fn shell(
        &mut self,
        mut frame: UiFrame,
        run: Option<RunId>,
        scene: Option<OwnerHandle>,
        image: ExternalImageId,
        size: Vec2,
        scale: f32,
        outputs: &[(ScreenMessage, Instant)],
        output_epoch: Option<u64>,
        diagnostic_lines: &[String],
        watermark: u64,
        font: &mut FontAtlas,
        images: &UiTextureAtlas,
    ) -> UiFrame {
        if scene.is_none() && outputs.is_empty() && diagnostic_lines.is_empty() {
            self.shell = None;
            return frame;
        }
        let key = SurfaceKey::new(run, size, scale, font, images).and_then(|surface| {
            if scene.is_some_and(|owner| Some(owner.run) != run) {
                return None;
            }
            Some(ShellKey {
                surface,
                base: MeshIdentity(frame.mesh.clone()),
                overlay: frame.overlay_mesh.clone().map(MeshIdentity),
                scene: scene.map(|owner| (owner, image)),
                outputs: if outputs.is_empty() { 0 } else { output_epoch? },
                diagnostics: (watermark, diagnostic_lines.len()),
            })
        });
        if let Some(mesh) = key.as_ref().and_then(|key| {
            self.shell
                .as_ref()
                .filter(|(previous, _)| previous == key && font.last_error().is_none())
                .map(|(_, mesh)| mesh.clone())
        }) {
            frame.mesh = mesh;
            frame.overlay_mesh = None;
            frame.mesh_changed = false;
            return frame;
        }
        self.shell = None;
        let mut renderer = eui::Renderer::new(font, Some(images));
        if scene.is_some() {
            // The renderer resolves the current image registry binding at draw time, not while composing vertices.
            renderer.draw_external_image(
                image,
                Rect::from_min_max(Vec2::ZERO, size),
                Color32::from_rgb(255, 255, 255),
            );
        }
        if renderer.draw_mesh(&frame.mesh).is_err() {
            return frame;
        }
        if let Some(overlay) = &frame.overlay_mesh {
            if renderer.draw_mesh(overlay).is_err() {
                return frame;
            }
        }
        for (index, (message, _)) in outputs.iter().enumerate() {
            let rgba = message
                .color
                .map(|value| (value.clamp(0., 1.) * 255.).round() as u8);
            renderer.draw_text(
                Vec2::new(16., 16. + index as f32 * 23.),
                &message.text,
                Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]),
                16.,
                Some((size.x - 32.).max(0.)),
            );
        }
        if !diagnostic_lines.is_empty() {
            let shown = diagnostic_lines.iter().rev().take(3).collect::<Vec<_>>();
            let top = (size.y - 32. - shown.len() as f32 * 24.).max(0.);
            renderer.draw_rect(
                Rect::from_min_max(Vec2::new(0., top), size),
                Some(Color32::from_rgba_unmultiplied(62, 15, 18, 245)),
                None,
            );
            renderer.draw_text(
                Vec2::new(12., top + 6.),
                &format!("项目运行诊断（{}条；其余运行内容继续保留）", watermark),
                Color32::from_rgb(255, 190, 170),
                14.,
                None,
            );
            for (index, line) in shown.iter().enumerate() {
                let visible = line.chars().take(150).collect::<String>();
                renderer.draw_text(
                    Vec2::new(12., top + 28. + index as f32 * 24.),
                    &visible,
                    Color32::from_rgb(255, 215, 205),
                    13.,
                    None,
                );
            }
        }
        frame.mesh = Arc::new(renderer.into_mesh());
        frame.overlay_mesh = None;
        frame.mesh_changed = true;
        if font.last_error().is_none() {
            if let Some(mut key) = key {
                key.surface.refresh_atlases(font, images);
                self.shell = Some((key, frame.mesh.clone()));
            }
        }
        frame
    }

    pub fn finish(&mut self, mut frame: UiFrame) -> UiFrame {
        // Removing a whole layer can return an unchanged base Arc that differs from the previous final output.
        frame.mesh_changed |= self
            .last_output
            .as_ref()
            .is_none_or(|(prev_base, prev_ov)| {
                !Arc::ptr_eq(prev_base, &frame.mesh)
                    || match (prev_ov.as_ref(), frame.overlay_mesh.as_ref()) {
                        (None, None) => false,
                        (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                        _ => true,
                    }
            });
        self.last_output = Some((frame.mesh.clone(), frame.overlay_mesh.clone()));
        frame
    }
}

fn merge_outputs(combined: &mut UiFrame, mut part: UiFrame) {
    combined.actions.append(&mut part.actions);
    combined.ui_events.append(&mut part.ui_events);
    combined
        .clipboard_requests
        .append(&mut part.clipboard_requests);
    combined
        .clipboard_reports
        .append(&mut part.clipboard_reports);
    if part.ime_position.is_some() {
        combined.ime_position = part.ime_position;
    }
    if part.cursor_icon.is_some() {
        combined.cursor_icon = part.cursor_icon;
    }
    if part.clipboard_text.is_some() {
        combined.clipboard_text = part.clipboard_text;
    }
    combined.animations_active |= part.animations_active;
    combined.wheel_consumed |= part.wheel_consumed;
}
fn finite(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}
fn valid_bounds(bounds: Rect) -> bool {
    finite(bounds.min)
        && finite(bounds.max)
        && bounds.min.x <= bounds.max.x
        && bounds.min.y <= bounds.max.y
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn resources() -> (FontAtlas, UiTextureAtlas) {
        (
            FontAtlas::with_manager(eui::FontManager::empty()),
            UiTextureAtlas::new(32, 32),
        )
    }
    fn identity(number: u8) -> RuntimeUiRenderable {
        RuntimeUiRenderable {
            owner: OwnerHandle {
                run: RunId::from_bytes([1; 16]).unwrap(),
                owner: blueprint::OwnerId::from_bytes([number; 16]).unwrap(),
                generation: 1,
            },
            asset: cell_player::prepared::FrozenAssetKey {
                asset: db::AssetId::from_bytes([number; 16]).unwrap(),
                pinned: None,
            },
            root: cell_ui::UiNodeId::from_bytes([number; 16]).unwrap(),
            region: format!("region-{number}"),
            mount_generation: 1,
        }
    }
    fn rectangle(font: &mut FontAtlas, images: &UiTextureAtlas) -> SharedUiMesh {
        let mut renderer = eui::Renderer::new(font, Some(images));
        renderer.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.)),
            Some(Color32::from_rgb(10, 20, 30)),
            None,
        );
        Arc::new(renderer.into_mesh())
    }
    fn part(number: u8, mesh: &SharedUiMesh) -> RegionPart {
        let mut frame = UiFrame::default();
        frame.mesh = mesh.clone();
        RegionPart {
            identity: Some(identity(number)),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.)),
            frame,
        }
    }
    fn region_frame(
        caches: &mut CompositionCaches,
        parts: Vec<RegionPart>,
        font: &mut FontAtlas,
        images: &UiTextureAtlas,
    ) -> UiFrame {
        caches.regions(
            parts,
            Some(identity(2).owner.run),
            Vec2::splat(100.),
            1.,
            font,
            images,
        )
    }

    #[test]
    fn static_regions_reuse_actual_composed_geometry_by_strong_arc_identity() {
        let (mut font, images) = resources();
        let source = rectangle(&mut font, &images);
        let mut caches = CompositionCaches::default();
        let first = region_frame(&mut caches, vec![part(2, &source)], &mut font, &images);
        assert!(!first.mesh.vertices.is_empty());
        assert!(first.mesh_changed);
        let second = region_frame(&mut caches, vec![part(2, &source)], &mut font, &images);
        assert!(!second.mesh_changed);
        assert!(Arc::ptr_eq(&first.mesh, &second.mesh));
        assert!(!Arc::ptr_eq(&source, &second.mesh));
        // An equal-content new allocation is a different source; no expensive content equality is guessed.
        let replacement = Arc::new(source.as_ref().clone());
        let third = region_frame(&mut caches, vec![part(2, &replacement)], &mut font, &images);
        assert!(third.mesh_changed);
        assert!(!Arc::ptr_eq(&second.mesh, &third.mesh));
    }

    #[test]
    fn cache_hits_consume_current_actions_input_ime_and_clipboard_once() {
        let (mut font, images) = resources();
        let source = rectangle(&mut font, &images);
        let mut caches = CompositionCaches::default();
        let first = region_frame(&mut caches, vec![part(2, &source)], &mut font, &images);
        let widget = eui::WidgetId::from_u128(72);
        let mut clipboard = eui::ClipboardClient::default();
        let request = clipboard.request(
            eui::ClipboardTarget {
                widget,
                edit_revision: 2,
                focus_generation: 3,
            },
            eui::ClipboardOperation::Copy,
            Some("current selection".into()),
        );
        let action = eui::UiAction::new(widget, eui::UiActionKind::Activated);
        let event = eui::UiEvent {
            target: widget,
            kind: eui::UiEventKind::Text(eui::UiTextEvent {
                text: "current input".into(),
            }),
        };
        let mut current = part(2, &source);
        current.frame.actions.push(action.clone());
        current.frame.ui_events.push(eui::widgets::UiEventRecord {
            widget,
            phase: eui::UiEventPhase::Target,
            event: event.clone(),
            propagation_stopped: false,
        });
        current.frame.clipboard_requests.push(request.clone());
        current.frame.clipboard_reports.push(eui::ClipboardReport {
            id: request.id,
            operation: Some(request.operation),
            status: eui::ClipboardStatus::Copied,
        });
        current.frame.clipboard_text = Some("current copy".into());
        current.frame.ime_position = Some(Vec2::new(8., 9.));
        current.frame.cursor_icon = Some(eui::CursorIcon::Grabbing);
        current.frame.animations_active = true;
        current.frame.wheel_consumed = true;
        let second = region_frame(&mut caches, vec![current], &mut font, &images);
        assert!(Arc::ptr_eq(&first.mesh, &second.mesh));
        assert!(second.actions == vec![action]);
        assert_eq!(second.ui_events.len(), 1);
        assert_eq!(second.ui_events[0].event, event);
        assert_eq!(second.clipboard_requests, vec![request]);
        assert_eq!(second.clipboard_reports.len(), 1);
        assert_eq!(second.clipboard_text.as_deref(), Some("current copy"));
        assert_eq!(second.ime_position, Some(Vec2::new(8., 9.)));
        assert_eq!(second.cursor_icon, Some(eui::CursorIcon::Grabbing));
        assert!(second.animations_active && second.wheel_consumed);
        let third = region_frame(&mut caches, vec![part(2, &source)], &mut font, &images);
        assert!(Arc::ptr_eq(&second.mesh, &third.mesh));
        assert!(third.actions.is_empty() && third.ui_events.is_empty());
        assert!(third.clipboard_requests.is_empty() && third.clipboard_reports.is_empty());
        assert!(third.clipboard_text.is_none() && third.ime_position.is_none());
        assert!(third.cursor_icon.is_none() && !third.animations_active && !third.wheel_consumed);
    }

    #[test]
    fn region_owner_mount_root_asset_order_clip_size_and_scale_changes_all_rebuild() {
        let (mut font, images) = resources();
        let source = rectangle(&mut font, &images);
        for case in 0..10 {
            let mut caches = CompositionCaches::default();
            let first = region_frame(
                &mut caches,
                vec![part(2, &source), part(3, &source)],
                &mut font,
                &images,
            );
            let mut parts = vec![part(2, &source), part(3, &source)];
            let mut size = Vec2::splat(100.);
            let mut scale = 1.;
            let mut run = identity(2).owner.run;
            match case {
                0 => parts[0].identity.as_mut().unwrap().owner.generation += 1,
                1 => parts[0].identity.as_mut().unwrap().mount_generation += 1,
                2 => {
                    parts[0].identity.as_mut().unwrap().root =
                        cell_ui::UiNodeId::from_bytes([9; 16]).unwrap()
                }
                3 => {
                    parts[0].identity.as_mut().unwrap().asset.pinned =
                        Some(db::AssetRevisionId::from_bytes([9; 16]).unwrap())
                }
                4 => parts[0].identity.as_mut().unwrap().region = "remounted".into(),
                5 => parts.swap(0, 1),
                6 => parts[0].bounds = Rect::from_min_max(Vec2::splat(1.), Vec2::splat(99.)),
                7 => size.x += 1.,
                8 => scale = 2.,
                9 => {
                    run = RunId::from_bytes([7; 16]).unwrap();
                    for part in &mut parts {
                        part.identity.as_mut().unwrap().owner.run = run;
                    }
                }
                _ => unreachable!(),
            }
            let changed = caches.regions(parts, Some(run), size, scale, &mut font, &images);
            assert!(changed.mesh_changed, "case {case}");
            assert!(!Arc::ptr_eq(&first.mesh, &changed.mesh), "case {case}");
        }
    }

    #[test]
    fn missing_identity_and_failed_geometry_never_install_a_reusable_candidate() {
        let (mut font, images) = resources();
        let source = rectangle(&mut font, &images);
        for invalid_bounds in [false, true] {
            let mut caches = CompositionCaches::default();
            let make = || {
                let mut part = part(2, &source);
                if invalid_bounds {
                    part.bounds.max.x = f32::NAN;
                } else {
                    part.identity = None;
                }
                part
            };
            let first = region_frame(&mut caches, vec![make()], &mut font, &images);
            let second = region_frame(&mut caches, vec![make()], &mut font, &images);
            assert!(first.mesh_changed && second.mesh_changed);
            assert!(!Arc::ptr_eq(&first.mesh, &second.mesh));
            assert!(caches.regions.is_none());
        }
    }

    #[test]
    fn unknown_run_or_nonfinite_surface_never_becomes_a_static_cache_hit() {
        let (mut font, images) = resources();
        let source = rectangle(&mut font, &images);
        for case in 0..3 {
            let mut caches = CompositionCaches::default();
            let run = (case != 0).then_some(identity(2).owner.run);
            let size = if case == 1 {
                Vec2::new(f32::NAN, 100.)
            } else {
                Vec2::splat(100.)
            };
            let scale = if case == 2 { f32::NAN } else { 1. };
            let first =
                caches.regions(vec![part(2, &source)], run, size, scale, &mut font, &images);
            let second =
                caches.regions(vec![part(2, &source)], run, size, scale, &mut font, &images);
            assert!(first.mesh_changed && second.mesh_changed);
            assert!(!Arc::ptr_eq(&first.mesh, &second.mesh));
            assert!(caches.regions.is_none());
        }
    }

    #[test]
    fn atlas_content_and_identity_changes_invalidate_region_geometry() {
        let (mut font, mut images) = resources();
        let source = rectangle(&mut font, &images);
        let mut caches = CompositionCaches::default();
        let first = region_frame(&mut caches, vec![part(2, &source)], &mut font, &images);
        images.insert_rgba8(1, 1, &[255, 0, 0, 255]);
        let pixel_change = region_frame(&mut caches, vec![part(2, &source)], &mut font, &images);
        assert!(!Arc::ptr_eq(&first.mesh, &pixel_change.mesh));
        let other_images = UiTextureAtlas::new(32, 32);
        let foreign_atlas = region_frame(
            &mut caches,
            vec![part(2, &source)],
            &mut font,
            &other_images,
        );
        assert!(!Arc::ptr_eq(&pixel_change.mesh, &foreign_atlas.mesh));
        font.trim_glyph_cache();
        let reset = region_frame(
            &mut caches,
            vec![part(2, &source)],
            &mut font,
            &other_images,
        );
        assert!(!Arc::ptr_eq(&foreign_atlas.mesh, &reset.mesh));
    }

    #[test]
    fn scene_shell_reuses_mesh_but_image_identity_and_run_rebinding_rebuild() {
        let (mut font, images) = resources();
        let base = rectangle(&mut font, &images);
        let mut caches = CompositionCaches::default();
        let image = ExternalImageId::new();
        let owner = identity(2).owner;
        let mut paint =
            |caches: &mut CompositionCaches, owner: OwnerHandle, image: ExternalImageId| {
                let mut frame = UiFrame::default();
                frame.mesh = base.clone();
                caches.shell(
                    frame,
                    Some(owner.run),
                    Some(owner),
                    image,
                    Vec2::splat(100.),
                    1.,
                    &[],
                    Some(0),
                    &[],
                    0,
                    &mut font,
                    &images,
                )
            };
        let first = paint(&mut caches, owner, image);
        assert!(!first.mesh.vertices.is_empty());
        let second = paint(&mut caches, owner, image);
        assert!(Arc::ptr_eq(&first.mesh, &second.mesh));
        assert!(!second.mesh_changed);
        let rebound = paint(&mut caches, owner, ExternalImageId::new());
        assert!(!Arc::ptr_eq(&second.mesh, &rebound.mesh));
        let mut other_owner = owner;
        other_owner.run = RunId::from_bytes([8; 16]).unwrap();
        let new_run = paint(&mut caches, other_owner, image);
        assert!(!Arc::ptr_eq(&rebound.mesh, &new_run.mesh));
    }

    #[test]
    fn removing_a_whole_shell_marks_the_final_output_changed_and_stop_drops_pins() {
        let (mut font, images) = resources();
        let base = rectangle(&mut font, &images);
        let mut caches = CompositionCaches::default();
        let owner = identity(2).owner;
        let image = ExternalImageId::new();
        let mut frame = UiFrame::default();
        frame.mesh = base.clone();
        let shown = caches.shell(
            frame,
            Some(owner.run),
            Some(owner),
            image,
            Vec2::splat(100.),
            1.,
            &[],
            Some(0),
            &[],
            0,
            &mut font,
            &images,
        );
        let shown = caches.finish(shown);
        assert!(shown.mesh_changed);
        let mut frame = UiFrame::default();
        frame.mesh = base.clone();
        let plain = caches.shell(
            frame,
            Some(owner.run),
            None,
            image,
            Vec2::splat(100.),
            1.,
            &[],
            Some(0),
            &[],
            0,
            &mut font,
            &images,
        );
        assert!(!plain.mesh_changed);
        let plain = caches.finish(plain);
        assert!(
            plain.mesh_changed,
            "old external-image layer must disappear from the GPU mesh"
        );
        let mut next = UiFrame::default();
        next.mesh = base.clone();
        assert!(!caches.finish(next).mesh_changed);
        caches.clear();
        assert!(caches.regions.is_none() && caches.shell.is_none() && caches.last_output.is_none());
    }

    #[test]
    fn output_replacement_and_expiry_rebuild_shell_without_replaying_frame_outputs() {
        let mut font = FontAtlas::with_manager(eui::FontManager::new());
        let images = UiTextureAtlas::new(32, 32);
        let base = rectangle(&mut font, &images);
        let mut caches = CompositionCaches::default();
        let image = ExternalImageId::new();
        let message = |text: &str| {
            (
                ScreenMessage {
                    text: text.into(),
                    color: [1.; 4],
                    duration: std::time::Duration::from_secs(2),
                    key: Some("same-slot".into()),
                },
                Instant::now(),
            )
        };
        let paint = |caches: &mut CompositionCaches,
                     font: &mut FontAtlas,
                     messages: &[(ScreenMessage, Instant)],
                     epoch: Option<u64>| {
            let mut frame = UiFrame::default();
            frame.mesh = base.clone();
            caches.shell(
                frame,
                None,
                None,
                image,
                Vec2::splat(100.),
                1.,
                messages,
                epoch,
                &[],
                0,
                font,
                &images,
            )
        };
        let messages = [message("one")];
        let first = paint(&mut caches, &mut font, &messages, Some(1));
        assert_eq!(font.last_error(), None);
        let second = paint(&mut caches, &mut font, &messages, Some(1));
        assert!(Arc::ptr_eq(&first.mesh, &second.mesh));
        let replaced = paint(&mut caches, &mut font, &[message("two")], Some(2));
        assert!(!Arc::ptr_eq(&second.mesh, &replaced.mesh));
        let expired = paint(&mut caches, &mut font, &[], Some(3));
        assert!(Arc::ptr_eq(&base, &expired.mesh));
        assert!(expired.mesh.glyphs.is_empty());
        let unknown = paint(&mut caches, &mut font, &messages, None);
        let unknown_again = paint(&mut caches, &mut font, &messages, None);
        assert!(!Arc::ptr_eq(&unknown.mesh, &unknown_again.mesh));
        assert!(
            caches.shell.is_none(),
            "exhausted output epoch must remain conservative"
        );
    }

    #[test]
    fn font_preparation_failure_is_never_saved_as_a_complete_shell() {
        let mut font = FontAtlas::with_manager(eui::FontManager::new());
        let images = UiTextureAtlas::new(32, 32);
        let seeded = font.layout_text("A", 16., Vec2::ZERO, None);
        assert_eq!(seeded.error(), None);
        assert_eq!(seeded.glyphs.len(), 1);
        let original_limits = font.limits();
        font.set_limits(eui::FontAtlasLimits {
            max_glyphs: 1,
            ..original_limits
        })
        .unwrap();
        let base = rectangle(&mut font, &images);
        let mut caches = CompositionCaches::default();
        let messages = [(
            ScreenMessage {
                text: "B".into(),
                color: [1.; 4],
                duration: std::time::Duration::from_secs(1),
                key: None,
            },
            Instant::now(),
        )];
        let image = ExternalImageId::new();
        let paint = |caches: &mut CompositionCaches, font: &mut FontAtlas| {
            let mut frame = UiFrame::default();
            frame.mesh = base.clone();
            caches.shell(
                frame,
                None,
                None,
                image,
                Vec2::splat(100.),
                1.,
                &messages,
                Some(1),
                &[],
                0,
                font,
                &images,
            )
        };
        paint(&mut caches, &mut font);
        assert!(font.last_error().is_some());
        assert_eq!(font.last_error(), Some(eui::FontLoadError::AtlasCapacity));
        assert!(caches.shell.is_none());
        font.set_limits(original_limits).unwrap();
        assert_eq!(font.take_error(), Some(eui::FontLoadError::AtlasCapacity));
        assert!(
            caches.shell.is_none(),
            "clearing the latch is not a complete shell"
        );
        let recovered = paint(&mut caches, &mut font);
        assert_eq!(font.last_error(), None);
        assert!(!recovered.mesh.glyphs.is_empty());
        assert!(caches.shell.is_some());
        let reused = paint(&mut caches, &mut font);
        assert!(Arc::ptr_eq(&recovered.mesh, &reused.mesh));
        assert!(!reused.mesh_changed);
    }
}
