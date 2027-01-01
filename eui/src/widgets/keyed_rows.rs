//! 键控动态行挂载：稳定行键 reconcile 的唯一实现。
//!
//! 属性面板（`eui_components::inspector::InspectorPanel`）与前端字段行
//! （`editor_ui_shared::field_rows::KeyedFieldRows`）共用本核心，不再各维护
//! 一套挂载/重排/事件路由逻辑。重排保留原控件与焦点，卸载一并移除路由。
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::declarative::DeclarativeError;
use crate::layout::{Align, LinearSlot};
use crate::widgets::{SizeBox, UiScene, VBox};
use crate::{Widget, WidgetId, WidgetRef};

fn error(message: impl Into<String>) -> DeclarativeError {
    DeclarativeError::Build {
        tag: "KeyedRowPanel".into(),
        message: message.into(),
    }
}

/// 待挂载行。根控件移入场景，事件来源和领域绑定随行键保留。
pub struct KeyedRow<M> {
    root: WidgetRef,
    sources: Vec<WidgetId>,
    metadata: M,
}

impl<M> KeyedRow<M> {
    pub fn new(root: WidgetRef, sources: Vec<WidgetId>, metadata: M) -> Self {
        Self {
            root,
            sources,
            metadata,
        }
    }
}

struct Mounted<M> {
    id: WidgetId,
    sources: Vec<WidgetId>,
    metadata: M,
}

/// 管理一个分组专用的 VBox。字段值变化时按键访问已挂载行，分组结构变化时才调整子控件。
pub struct KeyedRowPanel<K, M> {
    container: WidgetId,
    stretch_rows: bool,
    order: Vec<K>,
    rows: BTreeMap<K, Mounted<M>>,
    owners: HashMap<WidgetId, K>,
    /// 虚拟化上下占位（高度>0 时才挂载），与行同为容器子项并参与归属校验。
    top_spacer: Option<WidgetId>,
    bottom_spacer: Option<WidgetId>,
    spacer_heights: (f32, f32),
}

impl<K: Ord + Clone, M> KeyedRowPanel<K, M> {
    /// 行填满容器宽度（属性面板默认）。
    pub fn new(container: WidgetId) -> Self {
        Self::with_stretch(container, true)
    }

    pub fn with_stretch(container: WidgetId, stretch_rows: bool) -> Self {
        Self {
            container,
            stretch_rows,
            order: Vec::new(),
            rows: BTreeMap::new(),
            owners: HashMap::new(),
            top_spacer: None,
            bottom_spacer: None,
            spacer_heights: (0.0, 0.0),
        }
    }

    pub fn row(&mut self, key: &K) -> Option<&mut M> {
        Some(&mut self.rows.get_mut(key)?.metadata)
    }

    pub fn row_ref(&self, key: &K) -> Option<&M> {
        Some(&self.rows.get(key)?.metadata)
    }

    /// 当前挂载顺序的行键。
    pub fn order(&self) -> &[K] {
        &self.order
    }

    pub fn rows_mut(&mut self) -> impl Iterator<Item = &mut M> {
        self.rows.values_mut().map(|row| &mut row.metadata)
    }

    pub fn owner_for_widget(&self, id: WidgetId) -> Option<&K> {
        self.owners.get(&id)
    }

    /// 当前虚拟化占位高度（上, 下）。
    pub fn spacer_heights(&self) -> (f32, f32) {
        self.spacer_heights
    }

    pub fn reconcile(
        &mut self,
        scene: &mut UiScene,
        desired: &[K],
        build: impl FnMut(&K) -> Result<KeyedRow<M>, DeclarativeError>,
    ) -> Result<bool, DeclarativeError> {
        self.reconcile_windowed(scene, desired, 0.0, 0.0, build)
    }

    /// 窗口化挂载：只挂载 `desired` 行，上下以占位高度撑起未挂载区间的
    /// 滚动尺寸。占位与行同为容器子项，归属校验一并覆盖；高度变化只
    /// 更新占位控件，不重建行。先校验归属并构建缺失行，再修改场景。
    pub fn reconcile_windowed(
        &mut self,
        scene: &mut UiScene,
        desired: &[K],
        top_spacer: f32,
        bottom_spacer: f32,
        mut build: impl FnMut(&K) -> Result<KeyedRow<M>, DeclarativeError>,
    ) -> Result<bool, DeclarativeError> {
        let top_spacer = if top_spacer.is_finite() { top_spacer.max(0.0) } else { 0.0 };
        let bottom_spacer = if bottom_spacer.is_finite() { bottom_spacer.max(0.0) } else { 0.0 };
        if self.order == desired && self.spacer_heights == (top_spacer, bottom_spacer) {
            return Ok(false);
        }
        let wanted: BTreeSet<_> = desired.iter().collect();
        if wanted.len() != desired.len() {
            return Err(error("duplicate row identity"));
        }
        let expected_children: Vec<WidgetId> = self
            .top_spacer
            .into_iter()
            .chain(self.order.iter().map(|key| self.rows[key].id))
            .chain(self.bottom_spacer)
            .collect();
        let owned = scene.with_widget(self.container, |widget| {
            widget.as_any().downcast_ref::<VBox>().is_some_and(|group| {
                group
                    .children()
                    .iter()
                    .map(|child| child.id())
                    .eq(expected_children.iter().copied())
            })
        });
        if owned != Some(true) {
            return Err(error("inspector group was removed or rebound"));
        }

        let mut added = Vec::new();
        let mut order = Vec::with_capacity(desired.len());
        let mut new_ids = HashSet::new();
        for key in desired {
            if let Some(mounted) = self.rows.get(key) {
                order.push(mounted.id);
                continue;
            }
            let mut row = build(key)?;
            // 这些行在 Scene 首次应用主题后才挂载。未声明样式的组合控件也要从首帧跟随当前主题。
            scene.theme().apply_to_subtree(row.root.as_mut());
            let id = row.root.id();
            row.sources.push(id);
            let mut local = HashSet::new();
            row.sources.retain(|source| local.insert(*source));
            for source in &row.sources {
                if !new_ids.insert(*source) || scene.with_widget(*source, |_| ()).is_some() {
                    return Err(error("inspector row identity already mounted"));
                }
            }
            order.push(id);
            added.push((key.clone(), row));
        }

        let removed: Vec<_> = self
            .rows
            .keys()
            .filter(|key| !wanted.contains(key))
            .cloned()
            .collect();
        // 占位控件：高度>0 且尚不存在时新建；高度归零时在下方移除。
        let make_spacer = |height: f32| {
            let mut spacer = SizeBox::new();
            spacer.set_padding(math::Vec2::ZERO);
            spacer.set_height(Some(height));
            let id = spacer.id();
            (id, Box::new(spacer) as WidgetRef)
        };
        let mut new_top = None;
        let mut new_bottom = None;
        if top_spacer > 0.0 && self.top_spacer.is_none() {
            new_top = Some(make_spacer(top_spacer));
        }
        if bottom_spacer > 0.0 && self.bottom_spacer.is_none() {
            new_bottom = Some(make_spacer(bottom_spacer));
        }
        let final_top = if top_spacer > 0.0 {
            self.top_spacer.or_else(|| new_top.as_ref().map(|(id, _)| *id))
        } else {
            None
        };
        let final_bottom = if bottom_spacer > 0.0 {
            self.bottom_spacer.or_else(|| new_bottom.as_ref().map(|(id, _)| *id))
        } else {
            None
        };
        let mut final_order: Vec<WidgetId> = final_top.into_iter().collect();
        final_order.extend(order.iter().copied());
        final_order.extend(final_bottom);
        // 新行和现有子项都已校验，可以同步替换控件及其路由。
        scene
            .with_widget_mut(self.container, |widget| {
                let group = widget
                    .as_any_mut()
                    .downcast_mut::<VBox>()
                    .expect("validated inspector group");
                for key in removed {
                    let row = self.rows.remove(&key).expect("live inspector row");
                    group
                        .remove_child(row.id)
                        .expect("validated inspector group child");
                    for source in row.sources {
                        self.owners.remove(&source);
                    }
                }
                for (key, row) in added {
                    let id = row.root.id();
                    if self.stretch_rows {
                        group
                            .add_child_with_slot(
                                row.root,
                                LinearSlot {
                                    cross_align: Align::Stretch,
                                    ..Default::default()
                                },
                            )
                            .expect("valid inspector group slot");
                    } else {
                        group.add_child(row.root);
                    }
                    for source in &row.sources {
                        self.owners.insert(*source, key.clone());
                    }
                    self.rows.insert(
                        key,
                        Mounted {
                            id,
                            sources: row.sources,
                            metadata: row.metadata,
                        },
                    );
                }
                // 占位增删与高度更新（已存在的占位只改高度，不重建）。
                if top_spacer <= 0.0
                    && let Some(id) = self.top_spacer.take()
                {
                    group.remove_child(id).expect("validated top spacer");
                }
                if bottom_spacer <= 0.0
                    && let Some(id) = self.bottom_spacer.take()
                {
                    group.remove_child(id).expect("validated bottom spacer");
                }
                if let Some((id, spacer)) = new_top {
                    group.add_child(spacer);
                    self.top_spacer = Some(id);
                }
                if let Some((id, spacer)) = new_bottom {
                    group.add_child(spacer);
                    self.bottom_spacer = Some(id);
                }
                for (id, height) in [
                    (self.top_spacer, top_spacer),
                    (self.bottom_spacer, bottom_spacer),
                ] {
                    if let Some(id) = id
                        && height > 0.0
                    {
                        // 占位是容器直接子项，经 group 子项列表原地改高。
                        for child in group.children_mut() {
                            if child.id() == id
                                && let Some(spacer) =
                                    child.as_any_mut().downcast_mut::<SizeBox>()
                            {
                                spacer.set_height(Some(height));
                            }
                        }
                    }
                }
                group
                    .reorder_children(&final_order)
                    .expect("validated inspector order");
            })
            .ok_or_else(|| error("inspector group unavailable"))?;
        self.order = desired.to_vec();
        self.spacer_heights = (top_spacer, bottom_spacer);
        Ok(true)
    }
}

