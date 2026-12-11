//! 统一的 Scene 实体选择模型。
//!
//! 选择状态属于视图会话，不进入持久化文档或 Undo 历史；
//! `primary` 始终满足不变量：为空或必属于 `entities`。

use cell_3d::document::SceneEntityId;
use std::collections::BTreeSet;

/// 视口或层级点击时的选择更新意图。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMode {
    /// 用当前目标替换整个选择集合。
    Replace,
    /// 切换目标的选中状态（Ctrl / Cmd 点击）。
    Toggle,
    /// 将目标追加到当前选择集合（Shift 点击）。
    Add,
}

/// 场景编辑器的唯一实体选择状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SceneSelection {
    entities: Vec<SceneEntityId>,
    primary: Option<SceneEntityId>,
    generation: u64,
}

impl SceneSelection {
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前主选中实体（活动对象），必为空或包含于 `entities()`。
    pub fn primary(&self) -> Option<SceneEntityId> {
        self.primary
    }

    /// 按选择顺序去重排列的已选实体切片。
    pub fn entities(&self) -> &[SceneEntityId] {
        &self.entities
    }

    pub fn contains(&self, entity: SceneEntityId) -> bool {
        self.entities.contains(&entity)
    }

    pub fn len(&self) -> usize {
        self.entities.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// 每次选择集合或主选择实际变化时单调递增，用于视图零开销脏检查。
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// 用去重后的实体集合与主选择更新状态；若状态未变化则返回 `false` 且不推进 `generation`。
    pub fn set_many(
        &mut self,
        entities: Vec<SceneEntityId>,
        primary: Option<SceneEntityId>,
    ) -> bool {
        let mut seen = BTreeSet::new();
        let deduped: Vec<SceneEntityId> = entities
            .into_iter()
            .filter(|id| seen.insert(*id))
            .collect();
        let resolved_primary = primary
            .filter(|id| deduped.contains(id))
            .or_else(|| deduped.last().copied());
        if self.entities == deduped && self.primary == resolved_primary {
            return false;
        }
        self.entities = deduped;
        self.primary = resolved_primary;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    /// 单选一个实体。
    pub fn select_one(&mut self, entity: SceneEntityId) -> bool {
        self.set_many(vec![entity], Some(entity))
    }

    /// 清空当前选择集合与主选择。
    pub fn clear(&mut self) -> bool {
        if self.entities.is_empty() && self.primary.is_none() {
            return false;
        }
        self.entities.clear();
        self.primary = None;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    /// 按交互意图（替换 / 切换 / 追加）处理单个实体的拾取结果。
    pub fn apply_pick(&mut self, entity: SceneEntityId, mode: SelectionMode) -> bool {
        let mut next = self.entities.clone();
        match mode {
            SelectionMode::Replace => {
                next.clear();
                next.push(entity);
            }
            SelectionMode::Toggle => {
                if let Some(index) = next.iter().position(|id| *id == entity) {
                    next.remove(index);
                } else {
                    next.push(entity);
                }
            }
            SelectionMode::Add => {
                if !next.contains(&entity) {
                    next.push(entity);
                }
            }
        }
        let primary = next
            .contains(&entity)
            .then_some(entity)
            .or_else(|| next.last().copied());
        self.set_many(next, primary)
    }

    /// 根据当前快照过滤已删除或不存在的实体，并维护 `primary` 不变量。
    pub fn retain_existing(&mut self, mut keep: impl FnMut(SceneEntityId) -> bool) -> bool {
        let before_len = self.entities.len();
        self.entities.retain(|id| keep(*id));
        let mut changed = self.entities.len() != before_len;
        if self
            .primary
            .is_some_and(|id| !self.entities.contains(&id))
        {
            self.primary = self.entities.last().copied();
            changed = true;
        }
        if changed {
            self.generation = self.generation.wrapping_add(1);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn replace_toggle_add_and_generation_behave_consistently() {
        let mut ids = SequenceIdGenerator::new(1);
        let a: SceneEntityId = ids.generate();
        let b: SceneEntityId = ids.generate();
        let c: SceneEntityId = ids.generate();

        let mut selection = SceneSelection::new();
        assert_eq!(selection.generation(), 0);
        assert!(!selection.clear());

        assert!(selection.apply_pick(a, SelectionMode::Replace));
        assert_eq!(selection.entities(), &[a]);
        assert_eq!(selection.primary(), Some(a));
        assert_eq!(selection.generation(), 1);

        // No-op replace should not bump generation.
        assert!(!selection.apply_pick(a, SelectionMode::Replace));
        assert_eq!(selection.generation(), 1);

        // Add b -> [a, b], primary = b.
        assert!(selection.apply_pick(b, SelectionMode::Add));
        assert_eq!(selection.entities(), &[a, b]);
        assert_eq!(selection.primary(), Some(b));
        assert_eq!(selection.generation(), 2);

        // Toggle b off -> [a], primary falls back to a.
        assert!(selection.apply_pick(b, SelectionMode::Toggle));
        assert_eq!(selection.entities(), &[a]);
        assert_eq!(selection.primary(), Some(a));
        assert_eq!(selection.generation(), 3);

        // Toggle c on -> [a, c], primary = c.
        assert!(selection.apply_pick(c, SelectionMode::Toggle));
        assert_eq!(selection.entities(), &[a, c]);
        assert_eq!(selection.primary(), Some(c));
        assert_eq!(selection.generation(), 4);

        // Retain only a -> removes c, updates primary to a.
        assert!(selection.retain_existing(|id| id == a));
        assert_eq!(selection.entities(), &[a]);
        assert_eq!(selection.primary(), Some(a));
        assert_eq!(selection.generation(), 5);

        // Deduplicate & reject foreign primary in set_many.
        assert!(selection.set_many(vec![b, a, b], Some(c)));
        assert_eq!(selection.entities(), &[b, a]);
        assert_eq!(selection.primary(), Some(a));
        assert_eq!(selection.generation(), 6);
    }
}
