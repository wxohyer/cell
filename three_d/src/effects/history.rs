//! 粒子编辑器无头本地撤销/重做栈（`ParticleDraftHistory`）与资产结构差异摘要（`EffectAssetDiff`）。
//! 不依赖任何 UI 框架，可被桌面端、Web 端、自动化测试或命令行工具直接复用。
use super::EffectAsset;
use std::collections::BTreeMap;

/// 默认最大本地撤销步数（单步快照约数 KB，64 步内存占用极小）。
pub const DEFAULT_HISTORY_CAPACITY: usize = 64;

#[derive(Clone, Debug)]
struct HistoryEntry {
    label: String,
    snapshot: EffectAsset,
}

/// 粒子资产结构级差异摘要（按模块归类新增 / 删除 / 修改项）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectAssetDiff {
    pub global_changed: bool,
    pub systems_changed: bool,
    pub forces_changed: bool,
    pub colliders_changed: bool,
    pub emitters_added: Vec<String>,
    pub emitters_removed: Vec<String>,
    pub emitters_modified: Vec<String>,
    pub paths_added: Vec<String>,
    pub paths_removed: Vec<String>,
    pub paths_modified: Vec<String>,
    pub anchors_added: Vec<String>,
    pub anchors_removed: Vec<String>,
    pub anchors_modified: Vec<String>,
    pub resources_added: Vec<String>,
    pub resources_removed: Vec<String>,
    pub resources_modified: Vec<String>,
    pub surfaces_changed: bool,
    pub volumes_changed: bool,
}

impl EffectAssetDiff {
    pub fn is_empty(&self) -> bool {
        !self.global_changed
            && !self.systems_changed
            && !self.forces_changed
            && !self.colliders_changed
            && self.emitters_added.is_empty()
            && self.emitters_removed.is_empty()
            && self.emitters_modified.is_empty()
            && self.paths_added.is_empty()
            && self.paths_removed.is_empty()
            && self.paths_modified.is_empty()
            && self.anchors_added.is_empty()
            && self.anchors_removed.is_empty()
            && self.anchors_modified.is_empty()
            && self.resources_added.is_empty()
            && self.resources_removed.is_empty()
            && self.resources_modified.is_empty()
            && !self.surfaces_changed
            && !self.volumes_changed
    }

    /// 返回适合状态栏或提交前确认的紧凑中文差异摘要。
    pub fn summary_line(&self) -> String {
        if self.is_empty() {
            return "无变更".into();
        }
        let mut parts = Vec::new();
        if self.colliders_changed {
            parts.push("碰撞体".to_owned());
        }
        if self.forces_changed {
            parts.push("力场".to_owned());
        }
        if self.systems_changed {
            parts.push("系统".to_owned());
        }
        if self.global_changed {
            parts.push("全局".to_owned());
        }
        if let Some(s) = fmt_group(
            "发射器",
            self.emitters_added.len(),
            self.emitters_removed.len(),
            self.emitters_modified.len(),
        ) {
            parts.push(s);
        }
        if let Some(s) = fmt_group(
            "路径",
            self.paths_added.len(),
            self.paths_removed.len(),
            self.paths_modified.len(),
        ) {
            parts.push(s);
        }
        if let Some(s) = fmt_group(
            "锚点",
            self.anchors_added.len(),
            self.anchors_removed.len(),
            self.anchors_modified.len(),
        ) {
            parts.push(s);
        }
        if let Some(s) = fmt_group(
            "资源",
            self.resources_added.len(),
            self.resources_removed.len(),
            self.resources_modified.len(),
        ) {
            parts.push(s);
        }
        if self.surfaces_changed {
            parts.push("表面".to_owned());
        }
        if self.volumes_changed {
            parts.push("体积".to_owned());
        }
        parts.join(" · ")
    }
}

fn fmt_group(name: &str, added: usize, removed: usize, modified: usize) -> Option<String> {
    if added == 0 && removed == 0 && modified == 0 {
        return None;
    }
    let mut ops = Vec::new();
    if added > 0 {
        ops.push(format!("+{added}"));
    }
    if modified > 0 {
        ops.push(format!("~{modified}"));
    }
    if removed > 0 {
        ops.push(format!("-{removed}"));
    }
    Some(format!("{name} {}", ops.join("/")))
}

fn diff_named_items<'a, T: PartialEq + 'a>(
    before: impl IntoIterator<Item = &'a T>,
    after: impl IntoIterator<Item = &'a T>,
    id_of: impl Fn(&T) -> &str,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let before_map: BTreeMap<&str, &T> =
        before.into_iter().map(|item| (id_of(item), item)).collect();
    let after_map: BTreeMap<&str, &T> = after.into_iter().map(|item| (id_of(item), item)).collect();

    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();

    for (id, item) in &after_map {
        match before_map.get(id) {
            None => added.push((*id).to_owned()),
            Some(prev) if prev != item => modified.push((*id).to_owned()),
            Some(_) => {}
        }
    }
    for id in before_map.keys() {
        if !after_map.contains_key(id) {
            removed.push((*id).to_owned());
        }
    }
    (added, removed, modified)
}

/// 计算两个 `EffectAsset` 之间的结构化差异。
pub fn diff_effect_assets(before: &EffectAsset, after: &EffectAsset) -> EffectAssetDiff {
    let global_changed = before.name != after.name
        || before.profile != after.profile
        || before.tick_rate != after.tick_rate
        || before.duration_ticks != after.duration_ticks
        || before.play_mode != after.play_mode
        || before.seed != after.seed
        || before.wind != after.wind
        || before.preview_audio != after.preview_audio
        || before.audio_volume != after.audio_volume
        || before.audio_looping != after.audio_looping
        || before.sounds != after.sounds
        || before.metadata != after.metadata
        || before.attachment != after.attachment;

    let (emitters_added, emitters_removed, emitters_modified) =
        diff_named_items(before.emitters(), after.emitters(), |e| e.id.as_str());
    let (paths_added, paths_removed, paths_modified) =
        diff_named_items(&before.paths, &after.paths, |p| p.id.as_str());
    let (anchors_added, anchors_removed, anchors_modified) =
        diff_named_items(&before.anchors, &after.anchors, |a| a.id.as_str());
    let (resources_added, resources_removed, resources_modified) =
        diff_named_items(&before.resources, &after.resources, |r| r.id.as_str());

    EffectAssetDiff {
        global_changed,
        // Emitter edits have their own summary. Compare the parent and order of
        // surviving emitters so a move cannot disappear from the structural diff.
        forces_changed: before.force_fields != after.force_fields,
        colliders_changed: before.colliders != after.colliders
            || before.collider_bindings != after.collider_bindings,
        systems_changed: before.systems.len() != after.systems.len()
            || before.systems.iter().zip(&after.systems).any(|(a, b)| {
                a.id != b.id
                    || a.name != b.name
                    || a.enabled != b.enabled
                    || a.fire() != b.fire()
                    || a.fluid() != b.fluid()
                    || match (a.particles(), b.particles()) {
                        (Some(left), Some(right)) => left
                            .emitters
                            .iter()
                            .filter(|e| !emitters_removed.iter().any(|id| id == e.id.as_str()))
                            .map(|e| &e.id)
                            .ne(right
                                .emitters
                                .iter()
                                .filter(|e| !emitters_added.iter().any(|id| id == e.id.as_str()))
                                .map(|e| &e.id)),
                        _ => false,
                    }
            }),
        emitters_added,
        emitters_removed,
        emitters_modified,
        paths_added,
        paths_removed,
        paths_modified,
        anchors_added,
        anchors_removed,
        anchors_modified,
        resources_added,
        resources_removed,
        resources_modified,
        surfaces_changed: before.surfaces != after.surfaces,
        volumes_changed: before.volumes != after.volumes,
    }
}

/// 独立的本地草稿撤销/重做栈。
///
/// 维护：
/// - `baseline`: 当前已同步的作者基线快照（用于 `is_dirty()` 与 `diff_from_baseline()`）
/// - `current`: 当前正在预览/编辑的草稿
/// - `undo_stack` / `redo_stack`: 有界本地撤销与重做栈
#[derive(Clone, Debug)]
pub struct ParticleDraftHistory {
    baseline: EffectAsset,
    current: EffectAsset,
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    max_entries: usize,
}

impl ParticleDraftHistory {
    pub fn new(baseline: EffectAsset) -> Self {
        Self::with_capacity(baseline, DEFAULT_HISTORY_CAPACITY)
    }

    pub fn with_capacity(baseline: EffectAsset, max_entries: usize) -> Self {
        Self {
            current: baseline.clone(),
            baseline,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_entries: max_entries.max(1),
        }
    }

    /// 切换到新的作者基线并清空本地撤销/重做栈。
    pub fn reset(&mut self, baseline: EffectAsset) {
        self.current = baseline.clone();
        self.baseline = baseline;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn baseline(&self) -> &EffectAsset {
        &self.baseline
    }

    pub fn current(&self) -> &EffectAsset {
        &self.current
    }

    pub fn is_dirty(&self) -> bool {
        self.current != self.baseline
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|e| e.label.as_str())
    }

    /// 直接记录一次外部已完成的草稿变更（不做强制提交级校验，适用于编辑中的临时中间态）。
    /// 若 `next == self.current`，忽略且返回 `false`。
    pub fn record_snapshot(&mut self, label: impl Into<String>, next: EffectAsset) -> bool {
        if next == self.current {
            return false;
        }
        let prev = std::mem::replace(&mut self.current, next);
        self.push_undo(label.into(), prev);
        self.redo_stack.clear();
        true
    }

    /// 在克隆副本上执行原子编辑：
    /// - 若闭包返回 `Err`，当前草稿与历史栈保持不变；
    /// - 若 `validate == true` 且编辑结果未通过 `validate_committed()`，自动回滚并返回校验错误；
    /// - 若结果与当前草稿一致，不产生冗余撤销步。
    pub fn apply_edit<F, T>(
        &mut self,
        label: impl Into<String>,
        validate: bool,
        edit: F,
    ) -> Result<T, String>
    where
        F: FnOnce(&mut EffectAsset) -> Result<T, String>,
    {
        let mut candidate = self.current.clone();
        let value = edit(&mut candidate)?;
        if validate {
            candidate.validate_committed().map_err(|e| e.to_string())?;
        }
        if candidate != self.current {
            let prev = std::mem::replace(&mut self.current, candidate);
            self.push_undo(label.into(), prev);
            self.redo_stack.clear();
        }
        Ok(value)
    }

    /// 撤销最近一步本地编辑，返回被撤销的操作标签。
    pub fn undo(&mut self) -> Option<String> {
        let entry = self.undo_stack.pop()?;
        let current = std::mem::replace(&mut self.current, entry.snapshot);
        self.redo_stack.push(HistoryEntry {
            label: entry.label.clone(),
            snapshot: current,
        });
        Some(entry.label)
    }

    /// 重做最近一次被撤销的本地编辑，返回被重做的操作标签。
    pub fn redo(&mut self) -> Option<String> {
        let entry = self.redo_stack.pop()?;
        let current = std::mem::replace(&mut self.current, entry.snapshot);
        self.push_undo(entry.label.clone(), current);
        Some(entry.label)
    }

    /// 放弃本地草稿并恢复到 `baseline`（同时清空撤销/重做栈）。
    pub fn revert_to_baseline(&mut self) -> bool {
        let had_changes =
            self.is_dirty() || !self.undo_stack.is_empty() || !self.redo_stack.is_empty();
        self.current = self.baseline.clone();
        self.undo_stack.clear();
        self.redo_stack.clear();
        had_changes
    }

    /// 计算当前草稿相对 `baseline` 的结构差异。
    pub fn diff_from_baseline(&self) -> EffectAssetDiff {
        diff_effect_assets(&self.baseline, &self.current)
    }

    fn push_undo(&mut self, label: String, snapshot: EffectAsset) {
        if self.undo_stack.len() >= self.max_entries {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(HistoryEntry { label, snapshot });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::ops::{self, ParticlePreset};

    #[test]
    fn history_undo_redo_capacity_and_validation_rollback() {
        let base = ParticlePreset::Fountain.build("hist_test");
        let mut history = ParticleDraftHistory::with_capacity(base, 2);
        assert!(!history.is_dirty());
        assert!(!history.can_undo());
        assert!(!history.can_redo());

        // Step 1: add emitter
        let e1 = history
            .apply_edit("新建发射器", true, ops::add_default_emitter)
            .unwrap();
        assert_eq!(e1, 1);
        assert!(history.is_dirty());
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.undo_label(), Some("新建发射器"));

        // Step 2: add path
        history
            .apply_edit("新建路径", true, ops::add_default_path)
            .unwrap();
        assert_eq!(history.undo_len(), 2);

        // Invalid edit with validate=true must roll back cleanly without polluting stack
        let err = history.apply_edit("非法时长", true, |asset| {
            asset.duration_ticks = 0;
            Ok(())
        });
        assert!(err.is_err());
        assert_eq!(history.current().duration_ticks, 360);
        assert_eq!(history.undo_len(), 2);

        // Step 3: add anchor -> capacity=2 evicts oldest undo entry
        history
            .apply_edit("新建锚点", true, ops::add_default_anchor)
            .unwrap();
        assert_eq!(history.undo_len(), 2);
        assert_eq!(history.undo_label(), Some("新建锚点"));

        // Undo & redo
        assert_eq!(history.undo().as_deref(), Some("新建锚点"));
        assert_eq!(history.current().anchors.len(), 1);
        assert!(history.can_redo());
        assert_eq!(history.redo_label(), Some("新建锚点"));

        assert_eq!(history.redo().as_deref(), Some("新建锚点"));
        assert_eq!(history.current().anchors.len(), 2);
        assert!(!history.can_redo());

        // Diff summary reflects all changes from baseline
        let diff = history.diff_from_baseline();
        assert!(!diff.is_empty());
        assert_eq!(diff.emitters_added.len(), 1);
        assert_eq!(diff.paths_added.len(), 1);
        assert_eq!(diff.anchors_added.len(), 1);
        assert_eq!(diff.summary_line(), "发射器 +1 · 路径 +1 · 锚点 +1");

        // Revert clears dirty & stacks
        assert!(history.revert_to_baseline());
        assert!(!history.is_dirty());
        assert!(history.diff_from_baseline().is_empty());
        assert_eq!(history.diff_from_baseline().summary_line(), "无变更");
    }

    #[test]
    fn diff_detects_global_and_modified_items_accurately() {
        let before = ParticlePreset::SparksBurst.build("diff_test");
        let mut after = before.clone();
        after.seed = 9999;
        after.emitter_mut(0).unwrap().rate_per_second += 10;

        let diff = diff_effect_assets(&before, &after);
        assert!(diff.global_changed);
        assert_eq!(diff.emitters_modified, vec!["sparks".to_owned()]);
        assert_eq!(diff.summary_line(), "全局 · 发射器 ~1");
    }
}
