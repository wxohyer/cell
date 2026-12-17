//! 特效工作台的左侧结构浏览器（Hierarchy）与预览期显隐过滤。
mod context;
use super::force_kind::{FORCE_ICONS, FORCE_KINDS, force_icon};
use crate::fire_effect_preview::{DEBUG_FIELDS, WARMUP};
use cell_3d::{
    asset::LocalId,
    effects::{
        EffectAsset, EffectFrame, EffectSystemKind, FireColliderShape, FireObjectKind,
        MAX_EFFECT_EMITTERS, MAX_EFFECT_SYSTEMS, MAX_FIRE_OBJECTS, MAX_FIRE_SYSTEMS,
        MAX_FLUID_SYSTEMS, MAX_PARTICLES, Motion, ResourceKind, SurfaceGeometry,
        ops::{ColliderPrimitive, SystemTemplate},
    },
};
use eui::widgets::ScrollView;
use eui::{
    Align, DockItem, DockPanel, DockRegion, DockSize, IconRef, Insets, ItemLayout, Label,
    OverlaySlot, TextInput, TreeNode, TreeNodeIcon, TreeView, TreeViewStyle, UiAction,
    UiActionKind, UiActionValue, UiScene, UiSelectionKey, Widget, WidgetId, WidgetRef,
};
use math::Vec2;
use std::collections::{BTreeSet, VecDeque};

const COLLIDER_ELLIPSOID: &str = "cell/resources/mesh-ellipsoid";
const COLLIDER_BOX: &str = "cell/resources/mesh-box";
const COLLIDER_SPHERE: &str = "cell/resources/mesh-uv-sphere";
const FORCE_FOLDER: &str = "cell/resources/force-field";

/// 粒子编辑器当前选中的结构节点。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ParticleSelection {
    #[default]
    Global,
    ForceField,
    Force(usize),
    AudioTrack(LocalId),
    CurveFolder,
    ColliderFolder,
    Collider(usize),
    System(usize),
    FireObject(usize, usize),
    FluidBaffle(usize),
    Emitter(usize),
    Path(usize),
    Anchor(usize),
    Surface(usize),
    Volume(usize),
    Resource(usize),
}

impl ParticleSelection {
    pub fn system_index(&self, asset: &EffectAsset) -> Option<usize> {
        match *self {
            Self::System(i) | Self::FireObject(i, _) | Self::FluidBaffle(i) => Some(i),
            Self::Emitter(i) => asset.emitter_system(i),
            _ => None,
        }
    }

    pub fn key(&self, asset: &EffectAsset) -> String {
        match *self {
            Self::Global => "global".into(),
            Self::AudioTrack(ref id) => format!("audio:{}", id.as_str()),
            Self::Force(i) => asset.force_fields.get(i).map_or_else(
                || "global".into(),
                |f| format!("force:{}", f.object.id.as_str()),
            ),
            Self::ForceField => "field:wind".into(),
            Self::CurveFolder => "group:paths".into(),
            Self::ColliderFolder => "group:colliders".into(),
            Self::Collider(i) => asset.colliders.get(i).map_or_else(
                || "global".into(),
                |o| format!("collider:{}", o.id.as_str()),
            ),
            Self::System(i) => asset
                .systems
                .get(i)
                .map_or_else(|| "global".into(), |s| format!("system:{}", s.id.as_str())),
            Self::FluidBaffle(i) => asset
                .systems
                .get(i)
                .filter(|s| s.fluid().is_some())
                .map_or_else(|| "global".into(), |s| format!("baffle:{}", s.id.as_str())),
            Self::FireObject(i, j) => asset
                .systems
                .get(i)
                .and_then(|s| {
                    let object = s.fire()?.objects.get(j)?;
                    Some(object_key(&s.id, &object.id))
                })
                .unwrap_or_else(|| "global".into()),
            Self::Emitter(i) => asset
                .emitter(i)
                .map_or_else(|| "global".into(), |e| format!("emitter:{}", e.id.as_str())),
            Self::Path(i) => asset
                .paths
                .get(i)
                .map_or_else(|| "global".into(), |p| format!("path:{}", p.id.as_str())),
            Self::Anchor(i) => asset
                .anchors
                .get(i)
                .map_or_else(|| "global".into(), |a| format!("anchor:{}", a.id.as_str())),
            Self::Surface(i) => asset
                .surfaces
                .get(i)
                .map_or_else(|| "global".into(), |s| format!("surface:{}", s.id.as_str())),
            Self::Volume(i) => asset
                .volumes
                .get(i)
                .map_or_else(|| "global".into(), |v| format!("volume:{}", v.id.as_str())),
            Self::Resource(i) => asset.resources.get(i).map_or_else(
                || "global".into(),
                |r| format!("resource:{}", r.id.as_str()),
            ),
        }
    }

    pub fn from_key(key: &str, asset: &EffectAsset) -> Option<Self> {
        if key == "field:wind" {
            return Some(Self::ForceField);
        }
        if key == "group:paths" {
            return Some(Self::CurveFolder);
        }
        if key == "group:colliders" {
            return Some(Self::ColliderFolder);
        }
        if key == "global" {
            return Some(Self::Global);
        }
        let (kind, id) = key.split_once(':')?;
        match kind {
            "audio" => asset
                .sound(&LocalId::new(id).ok()?)
                .map(|sound| Self::AudioTrack(sound.id)),
            "collider" => asset
                .colliders
                .iter()
                .position(|o| o.id.as_str() == id)
                .map(Self::Collider),
            "force" => asset
                .force_fields
                .iter()
                .position(|f| f.object.id.as_str() == id)
                .map(Self::Force),
            "system" => asset
                .systems
                .iter()
                .position(|s| s.id.as_str() == id)
                .map(Self::System),
            "baffle" => asset
                .systems
                .iter()
                .position(|s| s.id.as_str() == id && s.fluid().is_some())
                .map(Self::FluidBaffle),
            "object" => asset.systems.iter().enumerate().find_map(|(i, s)| {
                s.fire()?
                    .objects
                    .iter()
                    .position(|o| object_key(&s.id, &o.id) == key)
                    .map(|j| Self::FireObject(i, j))
            }),
            "emitter" => asset
                .emitters()
                .position(|e| e.id.as_str() == id)
                .map(Self::Emitter),
            "path" => asset
                .paths
                .iter()
                .position(|p| p.id.as_str() == id)
                .map(Self::Path),
            "anchor" => asset
                .anchors
                .iter()
                .position(|a| a.id.as_str() == id)
                .map(Self::Anchor),
            "surface" => asset
                .surfaces
                .iter()
                .position(|s| s.id.as_str() == id)
                .map(Self::Surface),
            "volume" => asset
                .volumes
                .iter()
                .position(|v| v.id.as_str() == id)
                .map(Self::Volume),
            "resource" => asset
                .resources
                .iter()
                .position(|r| r.id.as_str() == id)
                .map(Self::Resource),
            _ => None,
        }
    }

    /// 资产结构变化时，确保选中项依然有效；若无效则回退到首个发射器或全局设置。
    pub fn clamp(&self, asset: &EffectAsset) -> Self {
        match *self {
            Self::Global | Self::CurveFolder | Self::ColliderFolder | Self::ForceField => {
                self.clone()
            }
            Self::AudioTrack(ref id) if asset.sound(id).is_some() => self.clone(),
            Self::Collider(i) if i < asset.colliders.len() => self.clone(),
            Self::Force(i) if i < asset.force_fields.len() => self.clone(),
            Self::System(i) if i < asset.systems.len() => Self::System(i),
            Self::FluidBaffle(i) if asset.systems.get(i).is_some_and(|s| s.fluid().is_some()) => {
                Self::FluidBaffle(i)
            }
            Self::FireObject(i, j)
                if asset
                    .systems
                    .get(i)
                    .and_then(|s| s.fire())
                    .is_some_and(|f| j < f.objects.len()) =>
            {
                Self::FireObject(i, j)
            }
            Self::Emitter(i) if i < asset.emitter_count() => Self::Emitter(i),
            Self::Path(i) if i < asset.paths.len() => Self::Path(i),
            Self::Anchor(i) if i < asset.anchors.len() => Self::Anchor(i),
            Self::Surface(i) if i < asset.surfaces.len() => Self::Surface(i),
            Self::Volume(i) if i < asset.volumes.len() => Self::Volume(i),
            Self::Resource(i) if i < asset.resources.len() => Self::Resource(i),
            _ => {
                if asset.emitter_count() > 0 {
                    Self::Emitter(0)
                } else if !asset.systems.is_empty() {
                    Self::System(0)
                } else if !asset.volumes.is_empty() {
                    Self::Volume(0)
                } else {
                    Self::Global
                }
            }
        }
    }
}

// A LocalId may itself contain a colon. Prefix the system ID with its byte length.
fn object_key(system: &LocalId, object: &LocalId) -> String {
    format!(
        "object:{}:{}:{}",
        system.as_str().len(),
        system.as_str(),
        object.as_str()
    )
}

/// 预览期单层显隐与 Solo 过滤器；属于可丢弃视图状态，不写入作者正文。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParticleVisibilityFilter {
    pub hidden_systems: BTreeSet<LocalId>,
    pub hidden_emitters: BTreeSet<LocalId>,
    pub hidden_surfaces: BTreeSet<LocalId>,
    pub hidden_volumes: BTreeSet<LocalId>,
    pub hidden_models: BTreeSet<LocalId>,
    pub hidden_paths: BTreeSet<LocalId>,
    pub hidden_colliders: BTreeSet<LocalId>,
    pub solo: bool,
    // 辅助分类仅影响视口绘制与拾取，独立于对象眼睛和作品画面。
    pub hide_emitters: bool,
    pub hide_colliders: bool,
    pub hide_curves: bool,
    pub hide_forces: bool,
    pub hide_anchors: bool,
    pub show_fire_grid: bool,
}

impl ParticleVisibilityFilter {
    pub fn show_all_objects(&mut self) {
        self.solo = false;
        self.hidden_systems.clear();
        self.hidden_emitters.clear();
        self.hidden_surfaces.clear();
        self.hidden_volumes.clear();
        self.hidden_models.clear();
        self.hidden_paths.clear();
        self.hidden_colliders.clear();
    }

    /// Solo follows selection and overlays the per-item eyes without rewriting them.
    pub fn toggle_solo(&mut self) {
        self.solo = !self.solo;
    }

    fn isolating(&self, selected: &ParticleSelection, asset: &EffectAsset) -> bool {
        self.solo
            && match *selected {
                ParticleSelection::Global
                | ParticleSelection::AudioTrack(_)
                | ParticleSelection::CurveFolder
                | ParticleSelection::ColliderFolder
                | ParticleSelection::ForceField => false,
                ParticleSelection::Resource(i) => asset
                    .resources
                    .get(i)
                    .is_some_and(|slot| slot.kind == ResourceKind::Model),
                _ => true,
            }
    }

    /// 视口辅助和对应编辑手柄共用此判定。Solo 只覆盖单项眼睛。
    pub fn is_visible(
        &self,
        item: &ParticleSelection,
        selected: &ParticleSelection,
        asset: &EffectAsset,
    ) -> bool {
        use ParticleSelection::*;
        let hidden = match *item {
            Emitter(_) => self.hide_emitters,
            Collider(_) | FluidBaffle(_) => self.hide_colliders,
            Path(_) => self.hide_curves,
            Force(_) => self.hide_forces,
            Anchor(_) => self.hide_anchors,
            FireObject(i, j) => asset
                .systems
                .get(i)
                .and_then(|s| s.fire()?.objects.get(j))
                .is_some_and(|o| match &o.kind {
                    FireObjectKind::Emitter(_) => self.hide_emitters,
                    FireObjectKind::Collider(_) => self.hide_colliders,
                    FireObjectKind::Force(_) => self.hide_forces,
                }),
            _ => false,
        };
        !hidden && self.is_layer_visible(item, selected, asset)
    }

    fn is_layer_visible(
        &self,
        item: &ParticleSelection,
        selected: &ParticleSelection,
        asset: &EffectAsset,
    ) -> bool {
        use ParticleSelection::*;
        let solo = self.isolating(selected, asset);
        let active = item == selected;
        match *item {
            System(i) => self.is_system_visible(i, selected, asset),
            Emitter(i) => asset
                .emitter(i)
                .is_some_and(|e| self.is_emitter_visible(&e.id, selected, asset)),
            FireObject(i, j) => {
                self.is_system_visible(i, selected, asset)
                    && (!solo || active || *selected == System(i))
                    && asset.systems[i]
                        .fire()
                        .and_then(|s| s.objects.get(j))
                        .is_some_and(|o| o.enabled)
            }
            FluidBaffle(i) => {
                self.is_system_visible(i, selected, asset)
                    && asset.systems[i].fluid().is_some_and(|f| f.baffle_enabled)
            }
            Surface(i) => asset
                .surfaces
                .get(i)
                .is_some_and(|s| self.is_surface_visible(&s.id, selected, asset)),
            Volume(i) => asset
                .volumes
                .get(i)
                .is_some_and(|v| self.is_volume_visible(&v.id, selected, asset)),
            Resource(i) => asset.resources.get(i).is_some_and(|slot| {
                slot.kind == ResourceKind::Model
                    && if solo {
                        active
                    } else {
                        !self.hidden_models.contains(&slot.id)
                    }
            }),
            Path(i) => asset
                .paths
                .get(i)
                .is_some_and(|p| self.is_path_visible(&p.id, selected, asset)),
            Collider(i) => asset.colliders.get(i).is_some_and(|o| {
                (active || o.enabled)
                    && if solo {
                        active
                    } else {
                        !self.hidden_colliders.contains(&o.id)
                    }
            }),
            Force(i) => asset
                .force_fields
                .get(i)
                .is_some_and(|f| active || (!solo && f.object.enabled)),
            Anchor(i) => i < asset.anchors.len() && (!solo || active),
            Global | AudioTrack(_) | CurveFolder | ColliderFolder | ForceField => !solo,
        }
    }

    pub(super) fn is_path_visible(
        &self,
        id: &LocalId,
        selected: &ParticleSelection,
        asset: &EffectAsset,
    ) -> bool {
        if self.isolating(selected, asset) {
            return matches!(selected,ParticleSelection::Path(i) if asset.paths.get(*i).is_some_and(|p| &p.id==id));
        }
        !self.hidden_paths.contains(id)
    }

    pub fn is_system_visible(
        &self,
        index: usize,
        selected: &ParticleSelection,
        asset: &EffectAsset,
    ) -> bool {
        asset.systems.get(index).is_some_and(|s| {
            s.enabled
                && if self.isolating(selected, asset) {
                    selected.system_index(asset) == Some(index)
                } else {
                    !self.hidden_systems.contains(&s.id)
                }
        })
    }

    pub fn is_emitter_visible(
        &self,
        id: &LocalId,
        selected: &ParticleSelection,
        asset: &EffectAsset,
    ) -> bool {
        if self.isolating(selected, asset)
            && let ParticleSelection::Emitter(i) = selected
        {
            if !asset.emitter(*i).is_some_and(|e| &e.id == id) {
                return false;
            }
        }
        (self.isolating(selected, asset) || !self.hidden_emitters.contains(id))
            && asset.systems.iter().enumerate().any(|(i, s)| {
                s.particles()
                    .is_some_and(|p| p.emitters.iter().any(|e| &e.id == id))
                    && self.is_system_visible(i, selected, asset)
            })
    }

    pub fn is_surface_visible(
        &self,
        id: &LocalId,
        selected: &ParticleSelection,
        asset: &EffectAsset,
    ) -> bool {
        let model = asset
            .surfaces
            .iter()
            .find(|s| &s.id == id)
            .and_then(|s| match &s.geometry {
                SurfaceGeometry::ModelPrimitive { model, .. } => Some(model),
                _ => None,
            });
        if self.isolating(selected, asset) {
            return match *selected {
                ParticleSelection::Surface(i) => asset.surfaces.get(i).is_some_and(|s| &s.id == id),
                ParticleSelection::Resource(i) => {
                    asset.resources.get(i).is_some_and(|r| Some(&r.id) == model)
                }
                _ => false,
            };
        }
        !self.hidden_surfaces.contains(id)
            && !model.is_some_and(|id| self.hidden_models.contains(id))
    }

    pub fn is_volume_visible(
        &self,
        id: &LocalId,
        selected: &ParticleSelection,
        asset: &EffectAsset,
    ) -> bool {
        if self.isolating(selected, asset) {
            return matches!(selected, ParticleSelection::Volume(i) if asset.volumes.get(*i).is_some_and(|v| &v.id == id));
        }
        !self.hidden_volumes.contains(id)
    }

    pub fn toggle_key(&mut self, key: &str) -> bool {
        let Some((kind, id)) = key.split_once(':') else {
            return false;
        };
        let Ok(local_id) = LocalId::new(id.to_owned()) else {
            return false;
        };
        let set = match kind {
            "system" => &mut self.hidden_systems,
            "emitter" => &mut self.hidden_emitters,
            "surface" => &mut self.hidden_surfaces,
            "volume" => &mut self.hidden_volumes,
            "resource" => &mut self.hidden_models,
            "path" => &mut self.hidden_paths,
            "collider" => &mut self.hidden_colliders,
            _ => return false,
        };
        if !set.remove(&local_id) {
            set.insert(local_id);
        }
        true
    }

    pub fn filter_frame(
        &self,
        frame: &mut EffectFrame,
        selected: &ParticleSelection,
        asset: &EffectAsset,
    ) {
        if !self.solo
            && self.hidden_systems.is_empty()
            && self.hidden_emitters.is_empty()
            && self.hidden_surfaces.is_empty()
            && self.hidden_volumes.is_empty()
            && self.hidden_paths.is_empty()
            && self.hidden_models.is_empty()
        {
            return;
        }
        let visible_system = |id: &LocalId| {
            asset
                .systems
                .iter()
                .enumerate()
                .any(|(i, s)| &s.id == id && self.is_system_visible(i, selected, asset))
        };
        frame.fluid.retain(|draw| visible_system(&draw.system));
        frame.fire.retain(|draw| visible_system(&draw.system));
        frame.particles.retain(|p| {
            if p.id.kind == cell_3d::effects::PATH_RENDER_KIND {
                self.is_path_visible(&p.id.emitter, selected, asset)
            } else {
                self.is_emitter_visible(&p.id.emitter, selected, asset)
            }
        });
        frame
            .surfaces
            .retain(|s| self.is_surface_visible(&s.id, selected, asset));
        frame
            .volumes
            .retain(|v| self.is_volume_visible(&v.id, selected, asset));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParticleHierarchyAction {
    ClearAudio(LocalId),
    JumpToBlueprint(ParticleSelection),
    AddSystem(SystemTemplate),
    ToggleIgnition(usize),
    ToggleBricks(usize),
    SetDebug(usize, usize),
    SetWarmup(usize, usize),
    AddFireObject(FireObjectType),
    Select(ParticleSelection),
    ToggleVisibility(String),
    ToggleSolo,
    ShowAll,
    AddEmitter,
    AddEmitterTo(ParticleSelection),
    AddFireObjectTo(ParticleSelection, FireObjectType),
    RenameNode(ParticleSelection, String),
    DeleteNode(ParticleSelection),
    AddPath,
    AddNurbs,
    CreateForce(usize),
    CreateCollider(ColliderPrimitive),
    AddAnchor,
    SetQuery(String),
    BlueprintReference { key: String, point: Vec2 },
    Handled,
}

#[derive(Clone, Debug)]
struct EffectDragState {
    key: String,
    start: Vec2,
    current: Vec2,
    active: bool,
}

/// 包装特效层级树，支持将可控节点（含声音对象）直接拖入右侧内嵌蓝图画布。
struct EffectHierarchyDragHost {
    id: WidgetId,
    bounds: math::Rect,
    scroll: ScrollView,
    menu: eui::ContextMenu,
    rename: TextInput,
    rename_key: Option<String>,
    drop_geometry: Option<(math::Rect, WidgetId, u64)>,
    drag: Option<EffectDragState>,
    pending_drops: std::rc::Rc<std::cell::RefCell<VecDeque<(String, Vec2)>>>,
    dirty: bool,
}

impl EffectHierarchyDragHost {
    fn new(
        scroll: ScrollView,
        pending_drops: std::rc::Rc<std::cell::RefCell<VecDeque<(String, Vec2)>>>,
    ) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            scroll,
            menu: eui::ContextMenu::themed(),
            rename: context::rename_input(),
            rename_key: None,
            drop_geometry: None,
            drag: None,
            pending_drops,
            dirty: true,
        }
    }

    fn set_drop_geometry(&mut self, geometry: Option<(math::Rect, WidgetId, u64)>) {
        if self.drop_geometry != geometry {
            // A new author revision or camera can reuse the same screen bounds.
            // Never resolve a previous gesture against that new canvas.
            self.drop_geometry = geometry;
            self.drag = None;
            self.pending_drops.borrow_mut().clear();
            self.dirty = true;
        }
    }

    fn is_draggable_key(key: &str) -> bool {
        key.starts_with("system:")
            || key.starts_with("emitter:")
            || key.starts_with("object:")
            || key.starts_with("anchor:")
            || key.starts_with("audio:")
            || key.starts_with("resource:")
    }

    fn tree(&self) -> Option<&TreeView> {
        self.scroll.content()?.as_any().downcast_ref::<TreeView>()
    }

    fn tree_mut(&mut self) -> Option<&mut TreeView> {
        self.scroll
            .content_mut()?
            .as_any_mut()
            .downcast_mut::<TreeView>()
    }
}

fn rect_contains(rect: math::Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl Widget for EffectHierarchyDragHost {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> math::Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        self.scroll.preferred_size()
    }

    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            self.scroll
                .invalidation()
                .max(self.menu.invalidation())
                .max(self.rename.invalidation())
        }
    }

    fn layout(&mut self, origin: Vec2, available: Vec2) {
        self.scroll.layout(origin, available);
        self.layout_rename();
        self.bounds = math::Rect::from_min_max(origin, origin + available);
    }

    fn render(&self, renderer: &mut eui::Renderer<'_>) {
        self.scroll.render(renderer);
        if self.rename_key.is_some() {
            renderer.push_clip(self.scroll.viewport_rect());
            renderer.render_widget(&self.rename);
            renderer.pop_clip();
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.scroll.mark_clean();
        self.menu.mark_clean();
        self.rename.mark_clean();
    }

    fn handle_event(&mut self, ctx: &mut eui::EventContext<'_>, event: &eui::UiEvent) {
        if self.rename_key.is_some() {
            if matches!(event.kind, eui::UiEventKind::Frame { .. }) {
                self.layout_rename();
            } else if ctx.target() == self.rename.id()
                && ctx.phase() == eui::UiEventPhase::Capture
                && matches!(&event.kind, eui::UiEventKind::Key(k) if k.key == eui::UiKey::Escape)
            {
                self.end_rename();
                if let Some(tree) = self.tree() {
                    ctx.request_focus_for(tree.id());
                }
                ctx.stop_propagation();
                ctx.request_paint();
            }
            return;
        }
        let Some((drop_bounds, _, _)) = self.drop_geometry else {
            return;
        };
        // TreeView owns the initial press. After crossing the drag threshold the
        // host owns capture, so subsequent events arrive directly at Target.
        if !matches!(
            ctx.phase(),
            eui::UiEventPhase::Capture | eui::UiEventPhase::Target
        ) {
            return;
        }
        let eui::UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        let point = pointer.position;
        match pointer.kind {
            eui::PointerEventKind::Down if pointer.button == eui::PointerButton::Primary => {
                let viewport = self.scroll.viewport_rect();
                if rect_contains(viewport, point) {
                    let local = point + self.scroll.scroll_offset();
                    let hit = self.tree().and_then(|tree| {
                        if tree.is_row_accessory_at(local) {
                            return None;
                        }
                        tree.key_at(local)
                            .filter(|k| Self::is_draggable_key(k))
                            .map(str::to_owned)
                    });
                    if let Some(key) = hit {
                        self.drag = Some(EffectDragState {
                            key,
                            start: point,
                            current: point,
                            active: false,
                        });
                    }
                }
            }
            eui::PointerEventKind::Move => {
                if let Some(mut drag) = self.drag.clone() {
                    drag.current = point;
                    if !drag.active && (point - drag.start).length_squared() > 16. {
                        drag.active = true;
                        if let Some(tree) = self.tree_mut() {
                            tree.cancel_pointer_interaction();
                        }
                        ctx.capture_pointer();
                        ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                    }
                    let active = drag.active;
                    self.drag = Some(drag);
                    if active {
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                }
            }
            eui::PointerEventKind::Up if pointer.button == eui::PointerButton::Primary => {
                if let Some(drag) = self.drag.take() {
                    if drag.active {
                        if rect_contains(drop_bounds, point) {
                            self.pending_drops.borrow_mut().push_back((drag.key, point));
                            ctx.emit_action(UiActionKind::Custom);
                        }
                        if let Some(tree) = self.tree_mut() {
                            tree.cancel_pointer_interaction();
                        }
                        ctx.set_cursor_icon(eui::CursorIcon::Default);
                        ctx.release_pointer();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                }
            }
            eui::PointerEventKind::Cancel => {
                if let Some(drag) = self.drag.take()
                    && drag.active
                {
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    ctx.release_pointer();
                    self.dirty = true;
                    ctx.request_paint();
                }
            }
            _ => {}
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.scroll);
        visitor(&self.menu);
        visitor(&self.rename);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.scroll);
        visitor(&mut self.menu);
        visitor(&mut self.rename);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FireObjectType {
    Emitter,
    Force,
    Collider,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HierarchySnapshotKey {
    sounds: Vec<(LocalId, String)>,
    name: String,
    systems: Vec<TreeSystem>,
    paths: Vec<(
        String,
        usize,
        Option<(cell_3d::parametric::SplineType, usize)>,
    )>,
    labels: Vec<Option<String>>,
    anchors: Vec<String>,
    surfaces: Vec<String>,
    volumes: Vec<String>,
    resources: Vec<(String, ResourceKind)>,
    colliders: Vec<(LocalId, String, bool, Option<ColliderPrimitive>)>,
    fields: Vec<(LocalId, String, bool, usize, Option<&'static str>)>,
    peak: usize,
    query: String,
    visibility: ParticleVisibilityFilter,
    selected: ParticleSelection,
    writable: bool,
    has_texture: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TreeSystem {
    id: LocalId,
    name: String,
    enabled: bool,
    fire: bool,
    fluid: Option<(&'static str, u32, bool)>,
    children: Vec<(LocalId, String, bool, Option<&'static str>)>,
}

/// 特效编辑器左侧结构树面板。
pub struct ParticleHierarchyPanel {
    tree: WidgetId,
    drag_host: WidgetId,
    menu: WidgetId,
    rename: WidgetId,
    source: Option<(
        crate::effect_author_inspector::EffectAuthorVersion,
        crate::effect_author_inspector::EffectViewLease,
        u64,
    )>,
    pending_drops: std::rc::Rc<std::cell::RefCell<VecDeque<(String, Vec2)>>>,
    search: WidgetId,
    solo: WidgetId,
    show_all: WidgetId,
    add_particle: WidgetId,
    add_fire: WidgetId,
    add_fluid: WidgetId,
    add_emitter: WidgetId,
    add_path: WidgetId,
    add_anchor: WidgetId,
    footer: WidgetId,
    footer_visibility: WidgetId,
    fire_visibility: WidgetId,
    fire_buttons: [WidgetId; 2],
    fire_debug: WidgetId,
    fire_warmup: WidgetId,
    fire_index: Option<usize>,
    query: String,
    primary_audio_name: Option<String>,
    last_key: Option<HierarchySnapshotKey>,
}

fn compact_toolbar_button(label: &str) -> eui::Button {
    let mut btn = eui::Button::new(label);
    btn.set_theme_style(|_, style| {
        style.font_size = 11.;
        style.padding = Vec2::new(6., 2.);
        style.min_size = Vec2::new(0., 22.);
    });
    btn
}

impl ParticleHierarchyPanel {
    pub fn new() -> (WidgetRef, Self) {
        let mut tree = TreeView::new();
        tree.set_theme_style(|theme, style| {
            *style = TreeViewStyle::compact_from_theme(theme);
            style.selected_color = theme.palette.selection_surface();
        });
        let tree_id = tree.id();
        let mut scroll = ScrollView::with_content(Box::new(tree));
        scroll.set_allow_horizontal_scroll(false);
        scroll.set_padding(Vec2::ZERO);
        scroll.set_theme_style(|_, style| {
            style.background = None;
            style.border_color = None;
            style.border_width = 0.;
            style.shadow = None;
            style.scrollbar.overlay = true;
        });

        let mut search = TextInput::new();
        search.set_placeholder("筛选系统、对象、资源…");
        search.set_theme_style(|_, style| {
            style.font_size = 12.;
            style.min_size = Vec2::new(0., 24.);
        });
        search.set_prefix_icon(Some(IconRef::from_static("cell/navigation/search")));
        let search_id = search.id();

        let solo_btn = compact_toolbar_button("Solo");
        let solo_id = solo_btn.id();
        let all_btn = compact_toolbar_button("全显");
        let show_all_id = all_btn.id();
        let add_emitter_btn = compact_toolbar_button("+发射器");
        let add_emitter_id = add_emitter_btn.id();
        let add_path_btn = compact_toolbar_button("+路径");
        let add_path_id = add_path_btn.id();
        let add_anchor_btn = compact_toolbar_button("+锚点");
        let add_anchor_id = add_anchor_btn.id();

        let mut toolbar = eui::HBox::new();
        toolbar.set_padding(Vec2::ZERO);
        toolbar.set_spacing(4.);
        for btn in [
            solo_btn,
            all_btn,
            add_emitter_btn,
            add_path_btn,
            add_anchor_btn,
        ] {
            toolbar
                .add_child_with_slot(
                    Box::new(btn),
                    eui::LinearSlot {
                        grow: 1.,
                        cross_align: Align::Stretch,
                        ..Default::default()
                    },
                )
                .expect("particle hierarchy toolbar button");
        }

        let particle_button = compact_toolbar_button("+ 粒子系统");
        let fire_button = compact_toolbar_button("+ 烟火模拟");
        let add_particle = particle_button.id();
        let add_fire = fire_button.id();
        let fluid_button = compact_toolbar_button("+ 流体系统");
        let add_fluid = fluid_button.id();
        let mut system_bar = eui::HBox::new();
        system_bar.set_padding(Vec2::ZERO);
        system_bar.set_spacing(4.);
        for button in [particle_button, fire_button, fluid_button] {
            system_bar
                .add_child_with_slot(
                    Box::new(button),
                    eui::LinearSlot {
                        grow: 1.,
                        cross_align: Align::Stretch,
                        ..Default::default()
                    },
                )
                .expect("effect system button");
        }

        let mut header_bar = eui::VBox::new();
        header_bar.set_spacing(4.);
        header_bar.set_padding(Vec2::new(6., 6.));
        header_bar
            .add_child_with_slot(
                Box::new(search),
                eui::LinearSlot {
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("particle hierarchy search row");
        header_bar
            .add_child_with_slot(
                Box::new(system_bar),
                eui::LinearSlot {
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("effect system row");
        header_bar
            .add_child_with_slot(
                Box::new(toolbar),
                eui::LinearSlot {
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("particle hierarchy toolbar row");

        let mut footer = Label::new("粒子预算：0 / 4096");
        footer.set_theme_style(|theme, style| {
            style.font_size = 11.;
            style.line_height = 1.25;
            style.padding = Vec2::ZERO;
            style.text_color = theme.palette.muted;
        });
        let footer_id = footer.id();
        let mut footer_bar = eui::VBox::new();
        footer_bar.set_padding(Vec2::new(6., 3.));
        footer_bar.set_spacing(0.);
        let mut budget = eui::Visibility::new(eui::WidgetVisibility::Visible);
        budget.set_child(Box::new(footer));
        let footer_visibility = footer_bar.push(budget);
        let mut controls = eui::HBox::new();
        controls.set_padding(Vec2::ZERO);
        controls.set_spacing(3.);
        let fire_buttons = ["熄火", "砖块"].map(|label| {
            let mut button = eui::Button::new(label);
            button.set_theme_style(|_, style| {
                style.font_size = 11.;
                style.padding = Vec2::new(3., 2.);
                style.min_size = Vec2::new(0., 22.);
            });
            controls.push(button)
        });
        fn add_choice<const WIDTH: u16>(controls: &mut eui::HBox, labels: Vec<String>) -> WidgetId {
            let mut select = eui::Select::new(labels);
            select.set_theme_style(|_, style| {
                style.size = Vec2::new(f32::from(WIDTH), 22.);
                style.padding = Vec2::new(4., 0.);
                style.action_width = 15.;
                style.font_size = 11.;
                style.option_height = 23.;
                style.popup_width = 116.;
            });
            select.set_popup_row_limit(Some(DEBUG_FIELDS.len()));
            controls.push(select)
        }
        let fire_debug = add_choice::<50>(
            &mut controls,
            DEBUG_FIELDS
                .iter()
                .map(|(_, name)| name.to_string())
                .collect(),
        );
        let fire_warmup = add_choice::<76>(
            &mut controls,
            WARMUP.iter().map(|(_, name)| name.to_string()).collect(),
        );
        let mut fire_controls = eui::Visibility::new(eui::WidgetVisibility::Collapsed);
        fire_controls.set_child(Box::new(controls));
        let fire_visibility = footer_bar.push(fire_controls);

        let mut dock = DockPanel::new();
        let dock_style = &mut dock.style_mut().container;
        dock_style.background = None;
        dock_style.border_color = None;
        dock.set_padding(Insets::default())
            .expect("zero particle hierarchy insets");
        dock.set_item_with_slot(
            DockRegion::Top,
            DockItem::with_widget(Box::new(header_bar), DockSize::Pixels(92.)).min_size(0.),
            OverlaySlot {
                horizontal: Align::Stretch,
                vertical: Align::Stretch,
                ..Default::default()
            },
        )
        .expect("particle hierarchy header");
        dock.set_item_with_slot(
            DockRegion::Bottom,
            DockItem::with_widget(Box::new(footer_bar), DockSize::Pixels(30.)).min_size(0.),
            OverlaySlot {
                horizontal: Align::Stretch,
                vertical: Align::Stretch,
                item: ItemLayout {
                    margin: Insets {
                        left: 8.,
                        right: 8.,
                        top: 3.,
                        bottom: 3.,
                    },
                    ..Default::default()
                },
            },
        )
        .expect("particle hierarchy footer");
        let pending_drops = std::rc::Rc::new(std::cell::RefCell::new(VecDeque::new()));
        let drag_host = EffectHierarchyDragHost::new(scroll, pending_drops.clone());
        let drag_host_id = drag_host.id();
        let menu_id = drag_host.menu.id();
        let rename = drag_host.rename.id();
        dock.set_center(drag_host);
        (
            Box::new(dock),
            Self {
                tree: tree_id,
                drag_host: drag_host_id,
                menu: menu_id,
                rename,
                source: None,
                pending_drops,
                search: search_id,
                solo: solo_id,
                show_all: show_all_id,
                add_particle,
                add_fire,
                add_fluid,
                add_emitter: add_emitter_id,
                add_path: add_path_id,
                add_anchor: add_anchor_id,
                footer: footer_id,
                footer_visibility,
                fire_visibility,
                fire_buttons,
                fire_debug,
                fire_warmup,
                fire_index: None,
                query: String::new(),
                primary_audio_name: None,
                last_key: None,
            },
        )
    }

    pub fn resource_row_bounds(&self, scene: &UiScene, key: &str) -> Option<math::Rect> {
        scene
            .with_widget(self.drag_host, |w| {
                let host = w.as_any().downcast_ref::<EffectHierarchyDragHost>()?;
                let rect = host.tree()?.row_bounds_for_key(key)?;
                let offset = host.scroll.scroll_offset();
                let viewport = host.scroll.viewport_rect();
                let min = rect.min - offset;
                let max = rect.max - offset;
                let clipped = math::Rect::from_min_max(
                    Vec2::new(min.x.max(viewport.min.x), min.y.max(viewport.min.y)),
                    Vec2::new(max.x.min(viewport.max.x), max.y.min(viewport.max.y)),
                );
                (clipped.width() > 0. && clipped.height() > 0.).then_some(clipped)
            })
            .flatten()
    }

    pub fn tree_id(&self) -> WidgetId {
        self.tree
    }

    pub fn sync_fire_controls(
        &mut self,
        scene: &mut UiScene,
        state: Option<(usize, bool, bool, &'static str, &'static str)>,
    ) {
        self.fire_index = state.map(|v| v.0);
        for (id, show) in [
            (self.footer_visibility, state.is_none()),
            (self.fire_visibility, state.is_some()),
        ] {
            let visibility = if show {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            };
            if scene.with_widget(id, |w| w.visibility()) != Some(visibility) {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(visibility);
                });
            }
        }
        if let Some((_, lit, bricks, debug, warmup)) = state {
            let labels = [
                if lit { "熄火" } else { "点火" },
                if bricks { "砖块✓" } else { "砖块" },
            ];
            for (id, selected) in [
                (
                    self.fire_debug,
                    DEBUG_FIELDS.iter().position(|(_, name)| *name == debug),
                ),
                (
                    self.fire_warmup,
                    WARMUP.iter().position(|(_, name)| *name == warmup),
                ),
            ] {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Select>()
                        .unwrap()
                        .set_selected(selected);
                });
            }
            for (id, label) in self.fire_buttons.into_iter().zip(labels) {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .unwrap()
                        .set_label(label);
                });
            }
        }
    }

    pub fn set_blueprint_drop_geometry(
        &self,
        scene: &mut UiScene,
        geometry: Option<(math::Rect, WidgetId, u64)>,
    ) {
        scene.with_widget_mut_preserving_structure(self.drag_host, |w| {
            if let Some(host) = w.as_any_mut().downcast_mut::<EffectHierarchyDragHost>() {
                host.set_drop_geometry(geometry);
            }
        });
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
    }

    /// The original slot has no stored label; only the host can resolve its authorized clip name.
    pub fn set_primary_audio_name(&mut self, name: Option<&str>) {
        let name = name.filter(|s| !s.is_empty());
        if self.primary_audio_name.as_deref() != name {
            self.primary_audio_name = name.map(str::to_owned);
        }
    }

    pub fn sync(
        &mut self,
        scene: &mut UiScene,
        asset: Option<&EffectAsset>,
        selected: &ParticleSelection,
        visibility: &ParticleVisibilityFilter,
        writable: bool,
    ) {
        let Some(asset) = asset else {
            if self.last_key.is_some() {
                self.dismiss_context(scene);
                scene.with_widget_mut_preserving_structure(self.tree, |w| {
                    if let Some(tree) = w.as_any_mut().downcast_mut::<TreeView>() {
                        tree.set_roots(Vec::new());
                    }
                });
                scene.with_widget_mut_preserving_structure(self.footer, |w| {
                    if let Some(label) = w.as_any_mut().downcast_mut::<Label>() {
                        label.set_text("正在读取特效结构…");
                    }
                });
                for id in [
                    self.add_particle,
                    self.add_fire,
                    self.add_fluid,
                    self.add_emitter,
                    self.add_path,
                    self.add_anchor,
                ] {
                    scene.with_widget_mut_preserving_structure(id, |w| {
                        if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                            btn.set_enabled(false);
                        }
                    });
                }
                self.last_key = None;
            }
            return;
        };

        let peak = asset.max_particle_candidates().unwrap_or(0);
        let has_texture = asset
            .resources
            .iter()
            .any(|r| r.kind == ResourceKind::Texture);
        let key = HierarchySnapshotKey {
            sounds: asset
                .sound_objects()
                .map(|sound| {
                    let name = if sound.id.as_str() == cell_3d::effects::DEFAULT_SOUND_ID {
                        self.primary_audio_name
                            .as_deref()
                            .unwrap_or("音轨")
                            .to_owned()
                    } else {
                        sound.name
                    };
                    (sound.id, name)
                })
                .collect(),
            name: asset.name.clone(),
            labels: asset
                .emitters()
                .map(|e| &e.display_name)
                .chain(asset.anchors.iter().map(|a| &a.display_name))
                .chain(asset.paths.iter().map(|p| &p.display_name))
                .chain(asset.resources.iter().map(|r| &r.display_name))
                .chain(asset.surfaces.iter().map(|s| &s.display_name))
                .chain(asset.volumes.iter().map(|v| &v.display_name))
                .cloned()
                .collect(),
            colliders: asset
                .colliders
                .iter()
                .map(|o| {
                    (
                        o.id.clone(),
                        o.name.clone(),
                        o.enabled,
                        match &o.kind {
                            FireObjectKind::Collider(c) => {
                                Some(ColliderPrimitive::from_shape(c.shape))
                            }
                            _ => None,
                        },
                    )
                })
                .collect(),
            fields: asset
                .force_fields
                .iter()
                .map(|f| {
                    (
                        f.object.id.clone(),
                        f.object.name.clone(),
                        f.object.enabled,
                        f.emitters.len(),
                        force_icon(&f.object.kind),
                    )
                })
                .collect(),
            systems: asset
                .systems
                .iter()
                .map(|s| TreeSystem {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    enabled: s.enabled,
                    fire: s.fire().is_some(),
                    fluid: s
                        .fluid()
                        .map(|f| (f.preset.name(), f.resolution, f.baffle_enabled)),
                    children: match &s.kind {
                        EffectSystemKind::FluidSystem(_) => Vec::new(),
                        EffectSystemKind::ParticleSystem(p) => p
                            .emitters
                            .iter()
                            .map(|e| (e.id.clone(), emitter_label(e), true, None))
                            .collect(),
                        EffectSystemKind::FireSimulation(f) => f
                            .objects
                            .iter()
                            .map(|o| (o.id.clone(), o.name.clone(), o.enabled, force_icon(&o.kind)))
                            .collect(),
                    },
                })
                .collect(),
            paths: asset
                .paths
                .iter()
                .map(|p| {
                    (
                        p.id.as_str().to_owned(),
                        p.segments.len(),
                        p.curve
                            .as_ref()
                            .and_then(|curve| curve.splines.first())
                            .map(|s| (s.spline_type, s.point_count())),
                    )
                })
                .collect(),
            anchors: asset
                .anchors
                .iter()
                .map(|a| a.id.as_str().to_owned())
                .collect(),
            surfaces: asset
                .surfaces
                .iter()
                .map(|s| s.id.as_str().to_owned())
                .collect(),
            volumes: asset
                .volumes
                .iter()
                .map(|v| v.id.as_str().to_owned())
                .collect(),
            resources: asset
                .resources
                .iter()
                .map(|r| (r.id.as_str().to_owned(), r.kind))
                .collect(),
            peak,
            query: self.query.clone(),
            visibility: visibility.clone(),
            selected: selected.clone(),
            writable,
            has_texture,
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }

        if !writable {
            self.dismiss_context(scene);
        }
        let roots = build_tree_nodes(
            self.tree,
            asset,
            selected,
            visibility,
            &self.query,
            &key.sounds,
        );
        let selected_key = selected.key(asset);
        scene.with_widget_mut_preserving_structure(self.tree, |w| {
            if let Some(tree) = w.as_any_mut().downcast_mut::<TreeView>() {
                tree.set_roots(roots);
                tree.set_selected_keys(std::slice::from_ref(&selected_key), Some(&selected_key));
            }
        });
        scene.with_widget_mut_preserving_structure(self.solo, |w| {
            if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                btn.set_label(if visibility.solo { "Solo ✓" } else { "Solo" });
            }
        });
        let total_path_points: usize = asset.paths.iter().map(|p| p.segments.len() * 4).sum();
        let fire = selected
            .system_index(asset)
            .and_then(|i| asset.systems.get(i)?.fire());
        let can_add = writable && asset.systems.len() < MAX_EFFECT_SYSTEMS;
        let emitter_space = asset.emitter_count() < MAX_EFFECT_EMITTERS;
        let objects = if let Some(f) = fire {
            let space = f.objects.len() < MAX_FIRE_OBJECTS;
            [
                ("+发射器", space),
                ("+曲线", asset.paths.len() < 8 && total_path_points < 256),
                ("+碰撞体", space),
            ]
        } else {
            [
                (
                    "+发射器",
                    emitter_space
                        && has_texture
                        && asset.systems.iter().any(|s| s.particles().is_some()),
                ),
                (
                    "+路径",
                    asset.paths.len() < 8 && total_path_points + 4 <= 256,
                ),
                ("+锚点", asset.anchors.len() < 8),
            ]
        };
        for (id, (label, enabled)) in [self.add_emitter, self.add_path, self.add_anchor]
            .into_iter()
            .zip(objects)
            .chain([
                (self.add_particle, ("+ 粒子系统", can_add && emitter_space)),
                (
                    self.add_fluid,
                    (
                        "+ 流体系统",
                        can_add && asset.fluid_count() < MAX_FLUID_SYSTEMS,
                    ),
                ),
                (
                    self.add_fire,
                    (
                        "+ 烟火模拟",
                        can_add && asset.fire_count() < MAX_FIRE_SYSTEMS,
                    ),
                ),
            ])
        {
            scene.with_widget_mut_preserving_structure(id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                    btn.set_label(label);
                    btn.set_enabled(writable && enabled);
                }
            });
        }
        let footer_text = format!(
            "系统 {} · 粒子峰值 {peak}/{MAX_PARTICLES}",
            asset.systems.len()
        );
        scene.with_widget_mut_preserving_structure(self.footer, |w| {
            if let Some(label) = w.as_any_mut().downcast_mut::<Label>() {
                label.set_text(footer_text);
            }
        });
        self.last_key = Some(key);
    }

    pub fn action(
        &self,
        asset: Option<&EffectAsset>,
        action: &UiAction,
    ) -> Option<ParticleHierarchyAction> {
        if action.source == self.search {
            return Some(match (&action.kind, &action.value) {
                (UiActionKind::ValueChanged, UiActionValue::Text(text)) => {
                    ParticleHierarchyAction::SetQuery(text.clone())
                }
                _ => ParticleHierarchyAction::Handled,
            });
        }
        if let Some(i) = self.fire_index
            && action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection { index, .. } = action.value
        {
            if action.source == self.fire_debug {
                return Some(ParticleHierarchyAction::SetDebug(i, index));
            }
            if action.source == self.fire_warmup {
                return Some(ParticleHierarchyAction::SetWarmup(i, index));
            }
        }
        if action.kind == UiActionKind::Activated {
            if let Some(i) = self.fire_index {
                let [ignition, bricks] = self.fire_buttons;
                if action.source == ignition {
                    return Some(ParticleHierarchyAction::ToggleIgnition(i));
                }
                if action.source == bricks {
                    return Some(ParticleHierarchyAction::ToggleBricks(i));
                }
            }
            if action.source == self.solo {
                return Some(ParticleHierarchyAction::ToggleSolo);
            }
            if action.source == self.show_all {
                return Some(ParticleHierarchyAction::ShowAll);
            }
            if action.source == self.add_particle {
                return Some(ParticleHierarchyAction::AddSystem(
                    SystemTemplate::ParticleSystem,
                ));
            }
            if action.source == self.add_fluid {
                return Some(ParticleHierarchyAction::AddSystem(
                    SystemTemplate::FluidSystem,
                ));
            }
            if action.source == self.add_fire {
                return Some(ParticleHierarchyAction::AddSystem(
                    SystemTemplate::FireSimulation,
                ));
            }
            let fire = self
                .last_key
                .as_ref()
                .is_some_and(|key| match key.selected {
                    ParticleSelection::System(i) | ParticleSelection::FireObject(i, _) => {
                        key.systems.get(i).is_some_and(|s| s.fire)
                    }
                    _ => false,
                });
            if fire {
                for (id, kind) in [
                    (self.add_emitter, FireObjectType::Emitter),
                    (self.add_anchor, FireObjectType::Collider),
                ] {
                    if action.source == id {
                        return Some(ParticleHierarchyAction::AddFireObject(kind));
                    }
                }
            }
            if action.source == self.add_emitter {
                return Some(ParticleHierarchyAction::AddEmitter);
            }
            if action.source == self.add_path {
                return Some(ParticleHierarchyAction::AddPath);
            }
            if action.source == self.add_anchor {
                return Some(ParticleHierarchyAction::AddAnchor);
            }
        }
        if action.source == self.drag_host && action.kind == UiActionKind::Custom {
            let mut drops = self.pending_drops.borrow_mut();
            if let Some((key, point)) = drops.pop_front() {
                return Some(ParticleHierarchyAction::BlueprintReference { key, point });
            }
            return Some(ParticleHierarchyAction::Handled);
        }
        if action.source != self.tree {
            return None;
        }
        let asset = asset?;
        match action.kind {
            UiActionKind::SelectionChanged => {
                let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } = &action.value
                else {
                    return Some(ParticleHierarchyAction::Handled);
                };
                ParticleSelection::from_key(key, asset)
                    .map(ParticleHierarchyAction::Select)
                    .or(Some(ParticleHierarchyAction::Handled))
            }
            UiActionKind::Custom => {
                let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } = &action.value
                else {
                    return Some(ParticleHierarchyAction::Handled);
                };
                Some(ParticleHierarchyAction::ToggleVisibility(key.clone()))
            }
            _ => Some(ParticleHierarchyAction::Handled),
        }
    }
}

/// UI-only labels keep the stable key available for bindings and search.
pub(super) fn emitter_name(asset: &EffectAsset, id: &LocalId) -> String {
    if let Some(name) = asset
        .emitters()
        .find(|e| &e.id == id)
        .and_then(|e| e.display_name.as_ref())
    {
        return name.clone();
    }
    let name = id.as_str();
    if name
        .strip_prefix("emitter_")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        && let Some(index) = asset.emitters().position(|e| e.id == *id)
    {
        return format!("粒子发射器 {}", index + 1);
    }
    name.to_owned()
}

fn emitter_label(e: &cell_3d::effects::Emitter) -> String {
    match e.motion {
        Motion::Path { .. } => "Path".into(),
        Motion::Ballistic { .. } => format!("{}/s", e.rate_per_second),
    }
}

fn build_tree_nodes(
    owner: WidgetId,
    asset: &EffectAsset,
    selected: &ParticleSelection,
    visibility: &ParticleVisibilityFilter,
    query: &str,
    sounds: &[(LocalId, String)],
) -> Vec<TreeNode> {
    let q = query.trim().to_lowercase();
    let matches = |label: &str| q.is_empty() || label.to_lowercase().contains(&q);
    let mut roots = Vec::new();
    let editable = !visibility.isolating(selected, asset);
    let eye = |row: TreeNode, visible: bool, label: &str, enabled: bool| {
        row.with_row_action(
            IconRef::from_static(if visible {
                "cell/actions/visibility"
            } else {
                "cell/actions/hidden"
            }),
            format!("{}{label}", if visible { "隐藏" } else { "显示" }),
            editable && enabled,
        )
    };

    if matches("特效") || matches(&asset.name) || matches("全局") || matches("global") {
        let name = if asset.name == "新建特效" {
            "特效"
        } else {
            asset.name.as_str()
        };
        let mut node = TreeNode::new(format!("{name} (全局)"))
            .with_id(eui::virtual_semantics_id(owner, "global"))
            .with_key("global")
            .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                "cell/resources/particle-system",
            )));
        node.secondary = Some(format!(
            "{:.2}s",
            f64::from(asset.duration_ticks) / f64::from(asset.tick_rate.max(1))
        ));
        roots.push(node);
    }

    let fields: Vec<_> = asset
        .force_fields
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            matches("力场") || matches(&f.object.name) || matches(f.object.id.as_str())
        })
        .map(|(i, f)| {
            let key = ParticleSelection::Force(i).key(asset);
            let mut row = TreeNode::new(&f.object.name)
                .with_id(eui::virtual_semantics_id(owner, &key))
                .with_key(&key)
                .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                    force_icon(&f.object.kind).unwrap_or(FORCE_FOLDER),
                )));
            row.secondary = Some(if !f.object.enabled {
                "已停用".into()
            } else if f.emitters.is_empty() {
                "未绑定".into()
            } else {
                format!("{} 个发射器", f.emitters.len())
            });
            row
        })
        .collect();
    for (i, system) in asset.systems.iter().enumerate() {
        let is_fire = system.fire().is_some();
        let fluid = system.fluid();
        let show_all = matches(&system.name)
            || matches(system.id.as_str())
            || fluid.is_some_and(|f| matches(f.preset.name()))
            || matches(if fluid.is_some() {
                "流体系统 浅水 FluidSystem"
            } else if is_fire {
                "烟火模拟 FireSimulation"
            } else {
                "粒子系统 ParticleSystem"
            });
        let children: Vec<_> = match &system.kind {
            EffectSystemKind::ParticleSystem(p) => p
                .emitters
                .iter()
                .filter_map(|e| {
                    let name = emitter_name(asset, &e.id);
                    if !show_all && !matches(&name) && !matches(e.id.as_str()) {
                        return None;
                    }
                    let visible = visibility.is_emitter_visible(&e.id, selected, asset);
                    let key = format!("emitter:{}", e.id.as_str());
                    let mut row = eye(
                        TreeNode::new(name)
                            .with_id(eui::virtual_semantics_id(owner, &key))
                            .with_key(&key)
                            .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                                "cell/resources/particle-emitter",
                            ))),
                        visible,
                        "发射器",
                        true,
                    );
                    row.secondary = Some(emitter_label(e));
                    Some(row)
                })
                .collect(),
            EffectSystemKind::FluidSystem(f) => {
                if show_all || matches("矩形挡板") {
                    let key = ParticleSelection::FluidBaffle(i).key(asset);
                    let mut row = TreeNode::new("矩形挡板")
                        .with_id(eui::virtual_semantics_id(owner, &key))
                        .with_key(&key)
                        .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                            "cell/resources/mesh-box",
                        )));
                    row.secondary = Some(
                        if f.baffle_enabled {
                            "碰撞体"
                        } else {
                            "已停用"
                        }
                        .into(),
                    );
                    vec![row]
                } else {
                    Vec::new()
                }
            }
            EffectSystemKind::FireSimulation(f) => f
                .objects
                .iter()
                .filter_map(|object| {
                    let (label, icon) = match &object.kind {
                        FireObjectKind::Emitter(_) => ("发射器", "cell/resources/fire-emitter"),
                        FireObjectKind::Force(_) => {
                            ("力场", force_icon(&object.kind).unwrap_or(FORCE_FOLDER))
                        }
                        FireObjectKind::Collider(c) => (
                            "碰撞体",
                            match c.shape {
                                FireColliderShape::Sphere { .. } => COLLIDER_SPHERE,
                                FireColliderShape::Ellipsoid { .. } => COLLIDER_ELLIPSOID,
                                FireColliderShape::Box { .. } => "cell/resources/mesh-box",
                            },
                        ),
                    };
                    if !show_all
                        && !matches(&object.name)
                        && !matches(object.id.as_str())
                        && !matches(label)
                    {
                        return None;
                    }
                    let key = object_key(&system.id, &object.id);
                    let mut row = TreeNode::new(&object.name)
                        .with_id(eui::virtual_semantics_id(owner, &key))
                        .with_key(&key)
                        .with_icon(TreeNodeIcon::reference(IconRef::from_static(icon)));
                    row.secondary = Some(if object.enabled {
                        label.into()
                    } else {
                        "已停用".into()
                    });
                    Some(row)
                })
                .collect(),
        };
        if !show_all && children.is_empty() {
            continue;
        }
        let visible = visibility.is_system_visible(i, selected, asset);
        let key = format!("system:{}", system.id.as_str());
        let mut row = eye(
            group_node(owner, &key, &system.name, String::new(), children).with_icon_beside_toggle(
                TreeNodeIcon::reference(IconRef::from_static(if fluid.is_some() {
                    "cell/resources/particle-fluid"
                } else if is_fire {
                    "cell/resources/particle-fire"
                } else {
                    "cell/resources/particle-classic"
                })),
            ),
            visible,
            "系统",
            system.enabled,
        );
        row.secondary = if system.enabled {
            fluid.map(|f| format!("{}²", f.resolution))
        } else {
            Some("已停用".into())
        };
        roots.push(row);
    }

    // Anchors group
    let anchor_icon = IconRef::from_static("cell/resources/particle-anchor");
    let anchor_nodes: Vec<TreeNode> = asset
        .anchors
        .iter()
        .filter(|a| matches(a.id.as_str()) || a.display_name.as_deref().is_some_and(matches))
        .map(|a| {
            let key = format!("anchor:{}", a.id.as_str());
            TreeNode::new(a.display_name.as_deref().unwrap_or(a.id.as_str()))
                .with_icon(TreeNodeIcon::reference(anchor_icon.clone()))
                .with_id(eui::virtual_semantics_id(owner, &key))
                .with_key(&key)
        })
        .collect();
    if !anchor_nodes.is_empty() {
        roots.push(
            group_node(
                owner,
                "group:anchors",
                "锚点",
                format!("{}/8", asset.anchors.len()),
                anchor_nodes,
            )
            .with_icon_beside_toggle(TreeNodeIcon::reference(anchor_icon)),
        );
    }

    // Surfaces group
    let surface_nodes: Vec<TreeNode> = asset
        .surfaces
        .iter()
        .filter(|s| matches(s.id.as_str()) || s.display_name.as_deref().is_some_and(matches))
        .map(|s| {
            let visible = visibility.is_surface_visible(&s.id, selected, asset);
            let key = format!("surface:{}", s.id.as_str());
            eye(
                TreeNode::new(s.display_name.as_deref().unwrap_or(s.id.as_str()))
                    .with_id(eui::virtual_semantics_id(owner, &key))
                    .with_key(&key),
                visible,
                "表面",
                true,
            )
        })
        .collect();
    if !surface_nodes.is_empty() {
        roots.push(group_node(
            owner,
            "group:surfaces",
            "表面层",
            format!("{}/4", asset.surfaces.len()),
            surface_nodes,
        ));
    }

    // Volumes group
    let volume_nodes: Vec<TreeNode> = asset
        .volumes
        .iter()
        .filter(|v| matches(v.id.as_str()) || v.display_name.as_deref().is_some_and(matches))
        .map(|v| {
            let visible = visibility.is_volume_visible(&v.id, selected, asset);
            let key = format!("volume:{}", v.id.as_str());
            let mut row = eye(
                TreeNode::new(v.display_name.as_deref().unwrap_or(v.id.as_str()))
                    .with_id(eui::virtual_semantics_id(owner, &key))
                    .with_key(&key),
                visible,
                "体积",
                true,
            );
            row.secondary = Some(format!("{} 步", v.ray_steps));
            row
        })
        .collect();
    if !volume_nodes.is_empty() {
        roots.push(group_node(
            owner,
            "group:volumes",
            "体积层",
            format!("{}/2", asset.volumes.len()),
            volume_nodes,
        ));
    }

    let icon = |name| TreeNodeIcon::reference(IconRef::from_static(name));
    let leaf = |key: String, label: &str, image| {
        TreeNode::new(label)
            .with_id(eui::virtual_semantics_id(owner, &key))
            .with_key(&key)
            .with_icon(icon(image))
    };
    let mut folders = Vec::new();
    for (key, label, kind) in [
        ("group:models", "模型", Some(ResourceKind::Model)),
        ("group:paths", "曲线", None),
        ("group:textures", "贴图", Some(ResourceKind::Texture)),
    ] {
        let all = matches("资源槽") || matches(label) || (kind.is_none() && matches("路径"));
        let children: Vec<_> = if let Some(kind) = kind {
            asset
                .resources
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.kind == kind
                        && (all
                            || matches(r.id.as_str())
                            || r.display_name.as_deref().is_some_and(matches))
                })
                .map(|(i, r)| {
                    let key = format!("resource:{}", r.id.as_str());
                    let mut row = TreeNode::new(r.display_name.as_deref().unwrap_or(r.id.as_str()))
                        .with_id(eui::virtual_semantics_id(owner, &key))
                        .with_key(&key);
                    if kind == ResourceKind::Model {
                        let item = ParticleSelection::Resource(i);
                        row = eye(
                            row.with_icon(icon("cell/resources/model")),
                            visibility.is_layer_visible(&item, selected, asset),
                            "模型",
                            true,
                        );
                    }
                    row
                })
                .collect()
        } else {
            asset
                .paths
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let spline = p.curve.as_ref().and_then(|curve| curve.splines.first());
                    let (label, icon) = if spline
                        .is_some_and(|s| s.spline_type == cell_3d::parametric::SplineType::Nurbs)
                    {
                        ("NURBS", "cell/resources/curve-nurbs")
                    } else {
                        ("Bézier", "cell/resources/curve-bezier")
                    };
                    if !all
                        && !matches(p.id.as_str())
                        && !p.display_name.as_deref().is_some_and(matches)
                        && !matches(label)
                    {
                        return None;
                    }
                    let item = ParticleSelection::Path(i);
                    let mut row = eye(
                        leaf(
                            item.key(asset),
                            p.display_name.as_deref().unwrap_or(p.id.as_str()),
                            icon,
                        ),
                        visibility.is_layer_visible(&item, selected, asset),
                        "曲线",
                        true,
                    );
                    row.secondary = Some(spline.map_or_else(
                        || format!("{} 段", p.segments.len()),
                        |s| format!("{label} · {} 点", s.point_count()),
                    ));
                    Some(row)
                })
                .collect()
        };
        if !all && children.is_empty() {
            continue;
        }
        let count = children.len();
        folders.push(
            group_node(owner, key, label, count.to_string(), children)
                .with_icon_beside_toggle(icon("cell/navigation/folder")),
        );
    }
    let show_all = matches("资源槽") || matches("碰撞体");
    let colliders: Vec<_> = asset
        .colliders
        .iter()
        .enumerate()
        .filter_map(|(i, object)| {
            let FireObjectKind::Collider(c) = &object.kind else {
                return None;
            };
            let (shape, image) = match c.shape {
                FireColliderShape::Box { .. } => ("盒体", COLLIDER_BOX),
                FireColliderShape::Sphere { .. } => ("球体", COLLIDER_SPHERE),
                FireColliderShape::Ellipsoid { .. } => ("椭球体", COLLIDER_ELLIPSOID),
            };
            if !show_all
                && !matches(shape)
                && !matches(&object.name)
                && !matches(object.id.as_str())
            {
                return None;
            }
            let item = ParticleSelection::Collider(i);
            let mut row = eye(
                leaf(item.key(asset), &object.name, image),
                visibility.is_layer_visible(&item, selected, asset),
                "碰撞体",
                true,
            );
            row.secondary = Some(if object.enabled { shape } else { "已停用" }.into());
            Some(row)
        })
        .collect();
    if show_all || !colliders.is_empty() {
        folders.push(
            group_node(
                owner,
                "group:colliders",
                "碰撞体",
                colliders.len().to_string(),
                colliders,
            )
            .with_icon_beside_toggle(icon("cell/navigation/folder")),
        );
    }
    let show_sounds = matches("资源槽") || matches("声音") || matches("音轨");
    let tracks = sounds
        .iter()
        .filter(|(id, name)| show_sounds || matches(name) || matches(id.as_str()))
        .map(|(id, name)| {
            leaf(
                ParticleSelection::AudioTrack(id.clone()).key(asset),
                name,
                "cell/resources/audio",
            )
        })
        .collect::<Vec<_>>();
    if show_sounds || !tracks.is_empty() {
        folders.push(
            group_node(
                owner,
                "group:audio",
                "声音",
                format!("{}/{}", tracks.len(), cell_3d::effects::MAX_EFFECT_SOUNDS),
                tracks,
            )
            .with_icon_beside_toggle(icon("cell/navigation/folder")),
        );
    }
    if !folders.is_empty() {
        roots.push(
            group_node(
                owner,
                "group:resources",
                "资源槽",
                format!("{}/32", asset.resources.len()),
                folders,
            )
            .with_icon_beside_toggle(icon("cell/navigation/folder-open")),
        );
    }
    if matches("力场") || matches("全局风力") || !fields.is_empty() {
        roots.push(
            group_node(
                owner,
                "field:wind",
                "力场",
                fields.len().to_string(),
                fields,
            )
            .with_icon_beside_toggle(icon(FORCE_FOLDER)),
        );
    }

    roots
}

fn group_node(
    owner: WidgetId,
    key: &str,
    label: &str,
    secondary: String,
    children: Vec<TreeNode>,
) -> TreeNode {
    let mut group = TreeNode::new(label)
        .with_id(eui::virtual_semantics_id(owner, key))
        .with_key(key);
    group.secondary = Some(secondary);
    group.expanded = true;
    group.children = children;
    group
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use eui::UiInput;

    #[test]
    fn changing_only_force_type_refreshes_the_visible_icon() {
        use super::super::force_kind::force_preset;
        use cell_3d::effects::{EffectForce, FireForce, FireObject};
        let mut asset = super::super::tests::sample_particle_asset();
        let mut object = FireObject::new(
            cell_3d::effects::ops::new_local_id("force"),
            "自定义",
            FireObjectKind::Force(FireForce {
                field: force_preset(0).unwrap(),
                targets: None,
            }),
        );
        object.enabled = false;
        asset.force_fields.push(EffectForce {
            object,
            emitters: vec![],
        });
        let (root, mut panel) = ParticleHierarchyPanel::new();
        let mut scene = UiScene::from_boxed(root);
        scene.update(Vec2::new(270., 800.), UiInput::default());
        for i in [0, 1, 2, 3, 0] {
            let FireObjectKind::Force(force) = &mut asset.force_fields[0].object.kind else {
                unreachable!()
            };
            force.field = force_preset(i).unwrap();
            panel.sync(
                &mut scene,
                Some(&asset),
                &ParticleSelection::Force(0),
                &Default::default(),
                true,
            );
            scene.with_widget(panel.tree,|w|{
                let tree=w.as_any().downcast_ref::<TreeView>().unwrap();
                let folder=tree.roots().iter().find(|r|r.key=="field:wind").unwrap();
                assert!(matches!(&folder.icon,Some(TreeNodeIcon::Ref(icon)) if icon==&IconRef::from_static(FORCE_FOLDER)));
                let expected=["cell/resources/force-wind","cell/resources/force-turbulence","cell/resources/force-vortex","cell/resources/force-radial"][i];
                assert!(matches!(&folder.children[0].icon,Some(TreeNodeIcon::Ref(icon)) if icon==&IconRef::from_static(expected)));
            }).unwrap();
        }
    }

    #[test]
    fn resource_and_force_menus_resolve_commands_without_mutating_on_open() {
        let asset = super::super::tests::sample_particle_asset();
        for selection in [
            ParticleSelection::ForceField,
            ParticleSelection::CurveFolder,
            ParticleSelection::ColliderFolder,
        ] {
            assert_eq!(selection.clamp(&asset), selection);
        }
        let (root, mut panel) = ParticleHierarchyPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let size = Vec2::new(270., 800.);
        scene.update(size, UiInput::default());
        panel.sync(
            &mut scene,
            Some(&asset),
            &ParticleSelection::Global,
            &Default::default(),
            true,
        );
        scene.update(size, UiInput::default());
        for key in [
            "group:resources",
            "group:models",
            "group:paths",
            "group:textures",
            "group:audio",
            "group:colliders",
            "field:wind",
        ] {
            assert!(panel.resource_row_bounds(&scene, key).is_some(), "{key}");
        }
        let roots = build_tree_nodes(
            panel.tree,
            &asset,
            &ParticleSelection::Global,
            &Default::default(),
            "",
            &[],
        );
        let fields = roots.iter().find(|node| node.key == "field:wind").unwrap();
        assert!(
            matches!(&fields.icon, Some(TreeNodeIcon::Ref(icon)) if icon == &IconRef::from_static("cell/resources/force-field"))
        );
        for (key, count) in [
            ("group:paths", 2),
            ("group:colliders", 3),
            ("field:wind", 4),
        ] {
            let action = UiAction::new(panel.tree, UiActionKind::ContextRequested).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(key.into())),
                },
            );
            assert_eq!(
                panel.context_action(&mut scene, &asset, &action),
                Some(ParticleHierarchyAction::Handled)
            );
            let ids = scene
                .with_widget(panel.menu, |w| {
                    let menu = w.as_any().downcast_ref::<eui::ContextMenu>().unwrap();
                    assert!(menu.is_visible());
                    if key == "field:wind" {
                        for (index, item) in menu
                            .items()
                            .iter()
                            .filter(|item| item.is_actionable())
                            .enumerate()
                        {
                            assert_eq!(
                                item.icon.as_ref(),
                                Some(&IconRef::from_static(FORCE_ICONS[index]))
                            );
                        }
                    }
                    menu.items()
                        .iter()
                        .filter(|i| i.is_actionable())
                        .map(|i| i.id)
                        .collect::<Vec<_>>()
                })
                .unwrap();
            assert_eq!(ids.len(), count);
            for (index, id) in ids.into_iter().enumerate() {
                let action = UiAction::new(panel.menu, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::StableId(id)),
                    },
                );
                let expected = match (key, index) {
                    ("group:paths", 0) => ParticleHierarchyAction::AddPath,
                    ("group:paths", 1) => ParticleHierarchyAction::AddNurbs,
                    ("group:colliders", i) => {
                        ParticleHierarchyAction::CreateCollider(ColliderPrimitive::ALL[i])
                    }
                    _ => ParticleHierarchyAction::CreateForce(index),
                };
                assert_eq!(
                    panel.context_action(&mut scene, &asset, &action),
                    Some(expected)
                );
            }
            scene.update(size, UiInput::default());
            let row = scene
                .with_widget(panel.menu, |w| {
                    let menu = w.as_any().downcast_ref::<eui::ContextMenu>().unwrap();
                    menu.item_bounds(if count == 2 { 1 } else { 2 }).unwrap()
                })
                .unwrap();
            let mut commands = Vec::new();
            for released in [false, true] {
                let output = scene.update(
                    size,
                    UiInput {
                        pointer: Some(eui::PointerState {
                            position: (row.min + row.max) * 0.5,
                            pressed: !released,
                            released,
                        }),
                        pointer_pressed: !released,
                        ..Default::default()
                    },
                );
                for action in output.actions {
                    if action.source == panel.menu && action.kind == UiActionKind::SelectionChanged
                    {
                        commands.push(panel.context_action(&mut scene, &asset, &action).unwrap());
                    }
                }
            }
            assert_eq!(
                commands,
                [match key {
                    "group:paths" => ParticleHierarchyAction::AddNurbs,
                    "group:colliders" =>
                        ParticleHierarchyAction::CreateCollider(ColliderPrimitive::Ellipsoid),
                    _ => ParticleHierarchyAction::CreateForce(2),
                }]
            );
        }
    }

    #[test]
    fn resource_eyes_and_solo_preserve_local_visibility_by_identity() {
        use cell_3d::effects::{EffectResource, EffectResourceSource, ops};
        let mut asset = ops::ParticlePreset::Fountain.build("eyes");
        let model = ParticleSelection::Resource(asset.resources.len());
        asset.resources.push(EffectResource {
            display_name: None,
            id: LocalId::new("preview").unwrap(),
            kind: ResourceKind::Model,
            source: EffectResourceSource::Alias {
                alias: "preview".into(),
            },
            preview_transform: None,
            preview_animation: None,
        });
        let curve = ParticleSelection::Path(ops::add_scene_path(&mut asset, false).unwrap());
        let collider = ParticleSelection::Collider(
            ops::add_collider(&mut asset, ColliderPrimitive::Box).unwrap(),
        );
        let items = [model, curve, collider];
        let original = asset.clone();
        let mut filter = ParticleVisibilityFilter::default();
        let owner = WidgetId::new_v4();
        for item in &items {
            let key = item.key(&asset);
            let row = |filter: &ParticleVisibilityFilter| {
                build_tree_nodes(owner, &asset, item, filter, "", &[])
                    .into_iter()
                    .find(|r| r.key == "group:resources")
                    .unwrap()
                    .children
                    .into_iter()
                    .flat_map(|folder| folder.children)
                    .find(|r| r.key == key)
                    .unwrap()
            };
            let visible = row(&filter);
            let overlay = ParticleVisibilityFilter {
                hide_curves: true,
                hide_colliders: true,
                ..filter.clone()
            };
            assert!(row(&overlay).same_row_action(&visible));
            assert!(filter.toggle_key(&key));
            assert!(!row(&filter).same_row_action(&visible));
            assert!(!filter.is_visible(item, item, &asset));
        }
        let previous = filter.clone();
        filter.toggle_solo();
        for selected in &items {
            for item in &items {
                assert_eq!(filter.is_visible(item, selected, &asset), item == selected);
            }
            assert!(!filter.is_visible(&ParticleSelection::Emitter(0), selected, &asset));
            assert!(!filter.is_visible(&ParticleSelection::Anchor(0), selected, &asset));
        }
        filter.toggle_solo();
        assert_eq!(filter, previous);
        assert_eq!(asset, original);
        let last = asset.resources.len() - 1;
        asset.resources.swap(0, last);
        assert!(!filter.is_visible(
            &ParticleSelection::Resource(0),
            &ParticleSelection::Global,
            &asset
        ));
    }

    #[test]
    fn guide_categories_hide_shapes_and_handles_without_filtering_the_effect() {
        use super::super::{force_kind::force_preset, guides::build_particle_guides_with_palette};
        use cell_3d::{
            effects::{EffectForce, FireForce, FireObject, ops},
            runtime::TimeSample,
        };
        let mut asset = ops::ParticlePreset::Fountain.build("guides");
        let fire = ops::add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
        asset.force_fields.push(EffectForce {
            object: FireObject::new(
                ops::new_local_id("force"),
                "涡旋",
                FireObjectKind::Force(FireForce {
                    field: force_preset(2).unwrap(),
                    targets: None,
                }),
            ),
            emitters: vec![],
        });
        let selected = ParticleSelection::Global;
        let guides = |filter: &ParticleVisibilityFilter| {
            build_particle_guides_with_palette(
                &asset,
                None,
                &selected,
                render::three_d::ViewportPalette::dark(),
                filter,
            )
            .0
            .particles
            .len()
        };
        let mut filter = ParticleVisibilityFilter::default();
        let all = guides(&filter);
        filter.hide_emitters = true;
        let fields = guides(&filter);
        assert!(fields < all && fields > asset.anchors.len());
        for item in [
            ParticleSelection::Emitter(0),
            ParticleSelection::FireObject(fire, 0),
        ] {
            assert!(!filter.is_visible(&item, &item, &asset));
        }
        filter.hide_forces = true;
        assert_eq!(guides(&filter), asset.anchors.len());
        assert!(!filter.is_visible(&ParticleSelection::Force(0), &selected, &asset));
        filter.hide_anchors = true;
        assert_eq!(guides(&filter), 0);
        assert!(!filter.is_visible(&ParticleSelection::Anchor(0), &selected, &asset));

        let mut frame = asset
            .compile()
            .unwrap()
            .evaluate(TimeSample::from_ticks(60., 0).unwrap(), &Default::default())
            .unwrap();
        assert!(!frame.particles.is_empty() && !frame.fire.is_empty());
        let original = frame.clone();
        filter.filter_frame(&mut frame, &selected, &asset);
        assert_eq!(frame, original);
    }

    #[test]
    fn curve_eye_hides_stroke_and_guides_without_disabling_motion() {
        use super::super::guides::build_particle_guides_with_palette;
        use cell_3d::{
            effects::{PATH_RENDER_KIND, ops},
            runtime::TimeSample,
        };
        let mut asset = ops::ParticlePreset::Fountain.build("path");
        let index = ops::add_scene_path(&mut asset, false).unwrap();
        let path = asset.paths[index].id.clone();
        asset.emitter_mut(0).unwrap().motion = Motion::Path { path, radius: 0. };
        ops::toggle_path_render(&mut asset, index).unwrap();
        let selected = ParticleSelection::Path(index);
        let program = asset.compile().unwrap();
        let frame = |filter: &ParticleVisibilityFilter| {
            let mut frame = program
                .evaluate(TimeSample::from_ticks(60., 0).unwrap(), &Default::default())
                .unwrap();
            filter.filter_frame(&mut frame, &selected, &asset);
            frame.particles
        };
        let guides = |filter: &ParticleVisibilityFilter| {
            build_particle_guides_with_palette(
                &asset,
                None,
                &selected,
                render::three_d::ViewportPalette::dark(),
                filter,
            )
            .0
            .particles
        };
        let mut filter = ParticleVisibilityFilter::default();
        let rendered = frame(&filter);
        let strokes = guides(&filter);
        filter.hide_emitters = true;
        assert_eq!(guides(&filter), strokes);
        filter.hide_curves = true;
        assert!(!filter.is_visible(&selected, &selected, &asset));
        assert_eq!(guides(&filter).len(), asset.anchors.len());
        assert_eq!(frame(&filter), rendered);
        filter.hide_curves = false;
        filter.hide_emitters = false;
        assert!(filter.toggle_key(&selected.key(&asset)));
        let particles = frame(&filter);
        assert!(!particles.is_empty());
        assert!(particles.iter().all(|p| p.id.kind != PATH_RENDER_KIND));
        assert_eq!(guides(&filter).len(), asset.anchors.len());
        filter.toggle_solo();
        let stroke = frame(&filter);
        assert!(!stroke.is_empty());
        assert!(stroke.iter().all(|p| p.id.kind == PATH_RENDER_KIND));
        assert!(guides(&filter).len() > asset.anchors.len());
        filter.toggle_solo();
        assert_eq!(particles, frame(&filter));
    }

    #[test]
    fn collider_folder_filters_shapes_and_resolves_identity_after_removal() {
        use cell_3d::effects::ops;
        let mut asset = super::super::tests::sample_particle_asset();
        ops::add_collider(&mut asset, ColliderPrimitive::Box).unwrap();
        ops::add_collider(&mut asset, ColliderPrimitive::Sphere).unwrap();
        let owner = WidgetId::new_v4();
        let sphere = ParticleSelection::Collider(1).key(&asset);
        let removed = ParticleSelection::Collider(0).key(&asset);
        for (index, query, expected) in [(0, "盒体", COLLIDER_BOX), (1, "球体", COLLIDER_SPHERE)]
        {
            let selected = ParticleSelection::Collider(index);
            let roots = build_tree_nodes(owner, &asset, &selected, &Default::default(), query, &[]);
            let resources = roots
                .iter()
                .find(|row| row.key == "group:resources")
                .unwrap();
            let folder = resources
                .children
                .iter()
                .find(|row| row.key == "group:colliders")
                .unwrap();
            let [row] = folder.children.as_slice() else {
                panic!()
            };
            assert_eq!(row.key, selected.key(&asset));
            assert!(
                matches!(&row.icon,Some(TreeNodeIcon::Ref(icon)) if icon==&IconRef::from_static(expected))
            );
        }
        ops::delete_collider(&mut asset, 0).unwrap();
        assert_eq!(ParticleSelection::from_key(&removed, &asset), None);
        assert_eq!(
            ParticleSelection::from_key(&sphere, &asset),
            Some(ParticleSelection::Collider(0))
        );
    }

    #[test]
    fn scene_path_templates_show_native_points_and_distinct_icons() {
        use cell_3d::effects::ops;
        let mut asset = super::super::tests::sample_particle_asset();
        for (nurbs, segments) in [(false, 1), (true, 4)] {
            let index = ops::add_scene_path(&mut asset, nurbs).unwrap();
            assert_eq!(asset.paths[index].segments.len(), segments);
        }
        let roots = build_tree_nodes(
            WidgetId::new_v4(),
            &asset,
            &ParticleSelection::Global,
            &Default::default(),
            "",
            &[],
        );
        let resources = roots.iter().find(|n| n.key == "group:resources").unwrap();
        let paths = resources
            .children
            .iter()
            .find(|n| n.key == "group:paths")
            .unwrap();
        assert_eq!(paths.children.len(), 2);
        for (row, (icon, subtitle)) in paths.children.iter().zip([
            ("cell/resources/curve-bezier", "Bézier · 2 点"),
            ("cell/resources/curve-nurbs", "NURBS · 5 点"),
        ]) {
            assert!(
                matches!(&row.icon, Some(TreeNodeIcon::Ref(key)) if key==&IconRef::from_static(icon))
            );
            assert_eq!(row.secondary.as_deref(), Some(subtitle));
        }
    }

    #[test]
    fn hierarchy_drag_releases_on_captured_host_once_and_cancels_outside() {
        let mut tree = TreeView::new();
        let tree_id = tree.id();
        let keys = [
            "emitter:emitter_1",
            "resource:soft_particle",
            "audio:audio",
            "audio:chime",
        ];
        tree.set_roots(keys.map(|key| TreeNode::new(key).with_key(key)).into());
        let pending = Default::default();
        let mut host =
            EffectHierarchyDragHost::new(ScrollView::with_content(Box::new(tree)), pending);
        let drops = host.pending_drops.clone();
        let host_id = host.id();
        let bounds = math::Rect::from_min_max(Vec2::new(320., 0.), Vec2::new(680., 300.));
        let canvas = WidgetId::new_v4();
        let mut lease = 1;
        host.set_drop_geometry(Some((bounds, canvas, lease)));
        let size = Vec2::new(260., 200.);
        let mut scene = UiScene::new(host);
        scene.update(size, UiInput::default());
        for key in keys {
            let label = scene
                .with_widget(tree_id, |w| {
                    w.as_any()
                        .downcast_ref::<TreeView>()
                        .unwrap()
                        .label_bounds_for_key(key)
                        .unwrap()
                })
                .unwrap();
            let start = (label.min + label.max) * 0.5;
            let pointer = |scene: &mut UiScene, position, down, released: bool| {
                scene
                    .update(
                        size,
                        UiInput {
                            pointer: Some(eui::PointerState {
                                position,
                                pressed: !released,
                                released,
                            }),
                            pointer_pressed: down,
                            ..Default::default()
                        },
                    )
                    .actions
                    .into_iter()
                    .filter(|a| a.source == host_id && a.kind == UiActionKind::Custom)
                    .count()
            };
            for (x, change_lease) in [(280., false), (480., true), (480., false)] {
                let end = Vec2::new(x, 100.);
                assert_eq!(pointer(&mut scene, start, true, false), 0);
                assert_eq!(
                    pointer(&mut scene, start + Vec2::new(8., 0.), false, false),
                    0
                );
                assert_eq!(pointer(&mut scene, end, false, false), 0);
                assert!(drops.borrow().is_empty());
                if change_lease {
                    lease += 1;
                    scene.with_widget_mut_preserving_structure(host_id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<EffectHierarchyDragHost>()
                            .unwrap()
                            .set_drop_geometry(Some((bounds, canvas, lease)));
                    });
                }
                let expected = x > 320. && !change_lease;
                assert_eq!(pointer(&mut scene, end, false, true), usize::from(expected));
                assert_eq!(
                    drops.borrow_mut().pop_front(),
                    expected.then(|| (key.to_owned(), end))
                );
            }
        }
    }

    #[test]
    fn system_rows_use_type_icons_after_filtering() {
        use cell_3d::effects::ops;
        let mut asset = ops::ParticlePreset::Fountain.build("mixed");
        let fire = ops::add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
        let fluid = ops::add_system(&mut asset, SystemTemplate::FluidSystem).unwrap();
        asset.systems[fluid].name = "浅池".into();
        asset.systems[fire].name = "营火".into();
        asset.systems[0].name = "上升火星".into();
        let owner = TreeView::new().id();
        for (index, icon) in [
            (fluid, "cell/resources/particle-fluid"),
            (fire, "cell/resources/particle-fire"),
            (0, "cell/resources/particle-classic"),
        ] {
            let name = &asset.systems[index].name;
            let rows = build_tree_nodes(
                owner,
                &asset,
                &ParticleSelection::Global,
                &ParticleVisibilityFilter::default(),
                name,
                &[],
            );
            let [row] = rows.as_slice() else {
                panic!("expected one matching system");
            };
            assert_eq!(&row.label, name);
            assert_eq!(row.key, ParticleSelection::System(index).key(&asset));
            assert!(row.expanded && !row.children.is_empty());
            assert!(matches!(&row.icon, Some(TreeNodeIcon::Ref(r)) if r.as_str() == icon));
        }
    }

    #[test]
    fn fire_collider_shape_icons_keep_the_object_key_when_filtered() {
        use cell_3d::effects::{FireCollider, FireObject, ops};
        let mut asset = ops::ParticlePreset::Fountain.build("mixed");
        let index = ops::add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
        let id = asset.systems[index].id.clone();
        let cases = [
            (
                "sphere",
                FireColliderShape::Sphere { radius: 0.5 },
                "cell/resources/mesh-uv-sphere",
            ),
            (
                "box",
                FireColliderShape::Box { size: [1.; 3] },
                "cell/resources/mesh-box",
            ),
        ];
        for (name, shape, _) in cases {
            asset.systems[index]
                .fire_mut()
                .unwrap()
                .objects
                .push(FireObject::new(
                    LocalId::new(name).unwrap(),
                    name,
                    FireObjectKind::Collider(FireCollider {
                        shape,
                        ..Default::default()
                    }),
                ));
        }
        let owner = TreeView::new().id();
        let rows = build_tree_nodes(
            owner,
            &asset,
            &ParticleSelection::Global,
            &ParticleVisibilityFilter::default(),
            "碰撞体",
            &[],
        );
        // Searching for 碰撞体 also matches the independent resources folder.
        let resources = rows
            .iter()
            .find(|row| row.key == "group:resources")
            .unwrap();
        assert!(
            resources
                .children
                .iter()
                .any(|row| row.key == "group:colliders")
        );
        let key = ParticleSelection::System(index).key(&asset);
        let fire = rows.iter().find(|row| row.key == key).unwrap();
        assert_eq!(fire.children.len(), 2);
        for (row, (name, _, icon)) in fire.children.iter().zip(cases) {
            assert_eq!(row.key, object_key(&id, &LocalId::new(name).unwrap()));
            assert_eq!(row.secondary.as_deref(), Some("碰撞体"));
            assert!(matches!(&row.icon, Some(TreeNodeIcon::Ref(r)) if r.as_str() == icon));
        }
    }

    #[test]
    fn generated_emitter_names_keep_the_original_binding_and_search_key() {
        use cell_3d::effects::ops;
        let mut asset = ops::ParticlePreset::Fountain.build("mixed");
        let index = ops::add_default_emitter(&mut asset).unwrap();
        let id = &asset.emitter(index).unwrap().id;
        let selection = ParticleSelection::Emitter(index);
        assert_eq!(emitter_name(&asset, id), "粒子发射器 2");
        assert_eq!(selection.key(&asset), format!("emitter:{}", id.as_str()));
        assert_eq!(
            emitter_name(&asset, &asset.emitter(0).unwrap().id),
            "water_jet"
        );
    }

    #[test]
    fn fluid_visibility_and_baffle_selection_follow_the_system_after_reordering() {
        use cell_3d::{effects::ops, runtime::TimeSample};
        let mut asset = ops::ParticlePreset::Fountain.build("mixed");
        let i = ops::add_system(&mut asset, SystemTemplate::FluidSystem).unwrap();
        ops::duplicate_system(&mut asset, i).unwrap();
        let key = ParticleSelection::FluidBaffle(i).key(&asset);
        ops::move_system(&mut asset, i, 0).unwrap();
        let selected = ParticleSelection::from_key(&key, &asset).unwrap();
        assert_eq!(selected, ParticleSelection::FluidBaffle(0));
        let program = asset.compile().unwrap();
        let sample = || {
            program
                .evaluate(TimeSample::from_ticks(30., 0).unwrap(), &Default::default())
                .unwrap()
        };
        let mut filter = ParticleVisibilityFilter::default();
        assert!(filter.toggle_key(&ParticleSelection::System(0).key(&asset)));
        let mut frame = sample();
        assert_eq!(frame.fluid.len(), 2);
        filter.filter_frame(&mut frame, &selected, &asset);
        assert_eq!(frame.fluid.len(), 1);
        assert_ne!(frame.fluid[0].system, asset.systems[0].id);
        filter.solo = true;
        let mut frame = sample();
        filter.filter_frame(&mut frame, &selected, &asset);
        assert_eq!(frame.fluid.len(), 1);
        assert_eq!(frame.fluid[0].system, asset.systems[0].id);
        assert!(frame.particles.is_empty());
    }

    #[test]
    fn copied_fire_objects_resolve_only_with_their_parent_identity() {
        use cell_3d::effects::ops;
        let mut asset = ops::ParticlePreset::Fountain.build("mixed");
        let first = ops::add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
        let copy = ops::duplicate_system(&mut asset, first).unwrap();
        let selection = ParticleSelection::FireObject(copy, 0);
        let key = selection.key(&asset);
        assert_ne!(ParticleSelection::FireObject(first, 0).key(&asset), key);
        let solo = ParticleVisibilityFilter {
            solo: true,
            ..Default::default()
        };
        assert!(solo.is_system_visible(copy, &selection, &asset));
        assert!(!solo.is_system_visible(first, &selection, &asset));
        assert!(!solo.is_emitter_visible(&asset.emitter(0).unwrap().id, &selection, &asset));
        asset.systems.swap(first, copy);
        assert_eq!(
            ParticleSelection::from_key(&key, &asset),
            Some(ParticleSelection::FireObject(first, 0))
        );
        ops::delete_system(&mut asset, first).unwrap();
        assert_eq!(ParticleSelection::from_key(&key, &asset), None);
    }

    #[test]
    fn fire_diagnostics_are_selectable_in_the_narrow_hierarchy() {
        let (root, mut panel) = ParticleHierarchyPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let size = Vec2::new(220., 500.);
        scene.update(size, UiInput::default());
        panel.sync_fire_controls(&mut scene, Some((1, true, true, "阴影", "预热 0.5s")));
        scene.update(size, UiInput::default());
        let mut edge = 0.;
        for id in [
            panel.fire_buttons[0],
            panel.fire_buttons[1],
            panel.fire_debug,
            panel.fire_warmup,
        ] {
            let rect = scene.with_widget(id, Widget::bounds).unwrap();
            assert!(
                rect.min.x >= edge && rect.width() > 20. && rect.max.x <= size.x,
                "{rect:?}"
            );
            edge = rect.max.x;
        }
        for (id, selected) in [(panel.fire_debug, 6), (panel.fire_warmup, 1)] {
            assert_eq!(
                scene.with_widget(id, |w| w
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .selected()),
                Some(Some(selected))
            );
        }
    }

    #[test]
    fn hierarchy_panel_lays_out_search_toolbar_and_tree_without_overlap() {
        let (root, panel) = ParticleHierarchyPanel::new();
        let mut scene = UiScene::from_boxed(root);
        for width in [220., 300.] {
            let size = Vec2::new(width, 500.);
            scene.update(size, UiInput::default());

            let search = scene.with_widget(panel.search, Widget::bounds).unwrap();
            let systems = [panel.add_particle, panel.add_fire, panel.add_fluid]
                .map(|id| scene.with_widget(id, Widget::bounds).unwrap());
            assert!(systems[0].min.y >= search.max.y && systems[0].max.x <= systems[1].min.x);
            assert!(systems[1].max.x <= systems[2].min.x && systems[2].max.x <= width);
            let buttons: Vec<_> = [
                panel.solo,
                panel.show_all,
                panel.add_emitter,
                panel.add_path,
                panel.add_anchor,
            ]
            .into_iter()
            .map(|id| scene.with_widget(id, Widget::bounds).unwrap())
            .collect();
            let tree = scene.with_widget(panel.tree, Widget::bounds).unwrap();
            let footer = scene.with_widget(panel.footer, Widget::bounds).unwrap();

            assert!(search.width() > 100. && search.height() >= 20.);
            for (i, btn) in buttons.iter().enumerate() {
                assert!(
                    btn.min.y >= systems[1].max.y,
                    "button {i} overlaps system buttons: {btn:?} vs {systems:?}"
                );
                assert!(
                    (btn.min.y - buttons[0].min.y).abs() < 0.5,
                    "button {i} not on same toolbar row: {btn:?} vs {:?}",
                    buttons[0]
                );
                assert!(btn.width() > 0. && btn.height() >= 18.);
                if i > 0 {
                    assert!(
                        btn.min.x >= buttons[i - 1].max.x - 0.5,
                        "button {i} overlaps previous button: {btn:?} vs {:?}",
                        buttons[i - 1]
                    );
                }
            }
            let toolbar_bottom = buttons.iter().map(|b| b.max.y).fold(0.0_f32, f32::max);
            let scroll = scene
                .with_widget(panel.drag_host, |w| {
                    w.as_any()
                        .downcast_ref::<EffectHierarchyDragHost>()
                        .unwrap()
                        .scroll
                        .bounds()
                })
                .expect("hierarchy scroll view");
            assert!(
                scroll.min.y >= toolbar_bottom,
                "scroll overlaps toolbar: {scroll:?} vs toolbar_bottom={toolbar_bottom}"
            );
            assert!(
                scroll.max.y <= footer.min.y + 0.5,
                "scroll overlaps footer: {scroll:?} vs {footer:?}"
            );
            assert!(
                scroll.height() > 350.,
                "scroll/tree area should fill remaining space, got height={}",
                scroll.height()
            );
            assert!(
                tree.min.y >= toolbar_bottom,
                "tree overlaps toolbar: {tree:?} vs toolbar_bottom={toolbar_bottom}"
            );
        }
    }
}
