//! 键控动态行挂载：稳定行键 reconcile 的唯一实现。
//!
//! 属性面板（`eui_components::inspector::InspectorPanel`）与前端字段行
//! （`editor_ui_shared::field_rows::KeyedFieldRows`）共用本核心，不再各维护
//! 一套挂载/重排/事件路由逻辑。重排保留原控件与焦点，卸载一并移除路由。
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::declarative::DeclarativeError;
use crate::layout::{Align, LinearSlot};
use crate::widgets::{UiScene, VBox};
use crate::{WidgetId, WidgetRef};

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

    /// 先校验归属并构建缺失行，再修改场景。重排保留原控件和焦点，卸载时一并移除事件路由。
    pub fn reconcile(
        &mut self,
        scene: &mut UiScene,
        desired: &[K],
        mut build: impl FnMut(&K) -> Result<KeyedRow<M>, DeclarativeError>,
    ) -> Result<bool, DeclarativeError> {
        if self.order == desired {
            return Ok(false);
        }
        let wanted: BTreeSet<_> = desired.iter().collect();
        if wanted.len() != desired.len() {
            return Err(error("duplicate row identity"));
        }
        let owned = scene.with_widget(self.container, |widget| {
            widget.as_any().downcast_ref::<VBox>().is_some_and(|group| {
                group
                    .children()
                    .iter()
                    .map(|child| child.id())
                    .eq(self.order.iter().map(|key| self.rows[key].id))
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
                group
                    .reorder_children(&order)
                    .expect("validated inspector order");
            })
            .ok_or_else(|| error("inspector group unavailable"))?;
        self.order = desired.to_vec();
        Ok(true)
    }
}

