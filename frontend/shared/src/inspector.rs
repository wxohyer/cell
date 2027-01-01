//! Inspector 的行级投影。先按可见行的依赖定位字段，再从领域视图读取展示值。
use std::collections::{BTreeMap, BTreeSet};

use eui::WidgetId;

/// 控件复用键。选中目标按集合比较，修订号由编辑租约管理，改名或提交后可沿用原控件。
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct RowKey<T> {
    pub view: WidgetId,
    pub targets: Vec<T>,
    pub field: String,
    pub variant: String,
}

impl<T: Ord> RowKey<T> {
    pub fn new(
        view: WidgetId,
        targets: impl IntoIterator<Item = T>,
        field: impl Into<String>,
        variant: impl Into<String>,
    ) -> Self {
        let mut targets: Vec<_> = targets.into_iter().collect();
        targets.sort();
        targets.dedup();
        Self {
            view,
            targets,
            field: field.into(),
            variant: variant.into(),
        }
    }
}

/// 行所依赖的字段、权限或选项来源。一个来源可以影响多行。
pub struct RowSpec<K, F> {
    pub key: K,
    pub dependencies: Vec<F>,
}

/// 用于比较的展示状态。领域可把错误提示、可编辑性等会改变行外观的信息纳入其中。
#[derive(Clone, Debug, PartialEq)]
pub struct RowState<V> {
    pub value: V,
}

pub trait InspectorDomain {
    type Key: Ord + Clone;
    type Dependency: Ord + Clone;
    type Value: PartialEq;
    fn read_row(&self, key: &Self::Key) -> Option<RowState<Self::Value>>;
}

/// 有明确来源时只核对订阅行。首次挂载或重建结构后可核对全部可见行。
pub enum InspectorChange<'a, F> {
    Fields(&'a [F]),
    AllVisible,
}

/// 单次投影的领域读取次数和变更回调次数。实际控件写入由领域前端另行统计。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InspectorProjectionWork {
    pub reads: usize,
    pub changed: usize,
}

/// 保存可见行的依赖及上次展示值。读取权限和作者状态由调用方传入的领域视图提供。
pub struct InspectorController<D: InspectorDomain> {
    subscribers: BTreeMap<D::Dependency, Vec<D::Key>>,
    visible: BTreeMap<D::Key, Option<RowState<D::Value>>>,
}

impl<D: InspectorDomain> Default for InspectorController<D> {
    fn default() -> Self {
        Self {
            subscribers: BTreeMap::new(),
            visible: BTreeMap::new(),
        }
    }
}

impl<D: InspectorDomain> InspectorController<D> {
    /// 控件挂载成功后再替换订阅。保留同键行的比较基线，移除折叠行的订阅和旧值，
    /// 让重新展开的行在首次刷新时读取当前值。
    pub fn set_rows(&mut self, specs: &[RowSpec<D::Key, D::Dependency>]) {
        self.subscribers.clear();
        let mut existing = std::mem::take(&mut self.visible);
        for spec in specs {
            self.visible
                .insert(spec.key.clone(), existing.remove(&spec.key).flatten());
            for dependency in &spec.dependencies {
                self.subscribers
                    .entry(dependency.clone())
                    .or_default()
                    .push(spec.key.clone());
            }
        }
    }

    /// 同一次刷新中，即使多个依赖同时命中，也只读取该行一次。
    pub fn refresh(
        &mut self,
        domain: &D,
        change: InspectorChange<'_, D::Dependency>,
        apply: impl FnMut(&D::Key, &RowState<D::Value>),
    ) -> InspectorProjectionWork {
        self.refresh_from(domain, change, apply)
    }

    /// 临时借用本帧的领域数据，返回后控制器只保留行的展示值。
    pub fn refresh_from<S>(
        &mut self,
        domain: &S,
        change: InspectorChange<'_, D::Dependency>,
        mut apply: impl FnMut(&D::Key, &RowState<D::Value>),
    ) -> InspectorProjectionWork
    where
        S: InspectorDomain<Key = D::Key, Dependency = D::Dependency, Value = D::Value>,
    {
        let mut work = InspectorProjectionWork::default();
        match change {
            InspectorChange::AllVisible => {
                for (key, last) in &mut self.visible {
                    project(domain, key, last, &mut apply, &mut work);
                }
            }
            InspectorChange::Fields(fields) => {
                let candidates: BTreeSet<_> = fields
                    .iter()
                    .filter_map(|field| self.subscribers.get(field))
                    .flatten()
                    .collect();
                for key in candidates {
                    let last = self
                        .visible
                        .get_mut(key)
                        .expect("subscriptions installed with visible rows");
                    project(domain, key, last, &mut apply, &mut work);
                }
            }
        }
        work
    }
}

fn project<D: InspectorDomain>(
    domain: &D,
    key: &D::Key,
    last: &mut Option<RowState<D::Value>>,
    apply: &mut impl FnMut(&D::Key, &RowState<D::Value>),
    work: &mut InspectorProjectionWork,
) {
    work.reads += 1;
    let value = domain.read_row(key);
    if *last != value {
        if let Some(state) = &value {
            apply(key, state);
            work.changed += 1;
        }
        *last = value;
    }
}

/// 分组折叠态按对象类型记忆（专业编辑器惯例：切回同类对象恢复上次展开状态）。
/// 编解码为稳定文本格式，供宿主经工作区偏好持久化；本类型不做 I/O。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CollapseMemory {
    by_type: BTreeMap<String, BTreeMap<String, bool>>,
}

impl CollapseMemory {
    /// 记录某类型某分组的展开态；与默认值相同也记录，恢复时以记录为准。
    pub fn record(&mut self, type_key: &str, group: &str, expanded: bool) {
        self.by_type
            .entry(type_key.to_owned())
            .or_default()
            .insert(group.to_owned(), expanded);
    }

    pub fn expanded(&self, type_key: &str, group: &str) -> Option<bool> {
        self.by_type.get(type_key)?.get(group).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.by_type.is_empty()
    }

    /// `类型\t分组\t0|1` 逐行；类型/分组名含制表符或换行时跳过该条，
    /// 避免坏数据污染整个偏好文件。
    pub fn encode(&self) -> String {
        let mut out = String::new();
        for (type_key, groups) in &self.by_type {
            for (group, expanded) in groups {
                if type_key.contains(['\t', '\n']) || group.contains(['\t', '\n']) {
                    continue;
                }
                out.push_str(type_key);
                out.push('\t');
                out.push_str(group);
                out.push('\t');
                out.push(if *expanded { '1' } else { '0' });
                out.push('\n');
            }
        }
        out
    }

    /// 容错解码：坏行跳过，条数与单行长度有硬预算，防偏好文件膨胀拖慢启动。
    pub fn decode(text: &str) -> Self {
        const MAX_ENTRIES: usize = 4096;
        let mut memory = Self::default();
        for line in text.lines().take(MAX_ENTRIES) {
            if line.len() > 256 {
                continue;
            }
            let mut parts = line.split('\t');
            let (Some(type_key), Some(group), Some(flag), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if type_key.is_empty() || group.is_empty() {
                continue;
            }
            match flag {
                "1" => memory.record(type_key, group, true),
                "0" => memory.record(type_key, group, false),
                _ => {}
            }
        }
        memory
    }
}

/// 大 schema 虚拟化窗口：给定行高、滚动偏移与视口高，算出应挂载的行区间
/// 及上下占位高度。`VirtualList` 只绘制文本项、不能承载编辑行，故属性
/// 面板虚拟化走「窗口化挂载 + 占位」路线，本函数是其纯计算核心。
#[derive(Clone, Debug, PartialEq)]
pub struct RowWindow {
    pub range: std::ops::Range<usize>,
    pub top_spacer: f32,
    pub bottom_spacer: f32,
}

pub fn row_window(
    row_heights: &[f32],
    scroll_offset: f32,
    viewport_height: f32,
    overscan_rows: usize,
) -> RowWindow {
    let total: f32 = row_heights.iter().sum();
    if row_heights.is_empty() || viewport_height <= 0.0 {
        return RowWindow {
            range: 0..0,
            top_spacer: 0.0,
            bottom_spacer: total,
        };
    }
    let offset = scroll_offset.clamp(0.0, (total - viewport_height).max(0.0));
    let mut start = row_heights.len();
    let mut end = row_heights.len();
    let mut cursor = 0.0f32;
    for (index, height) in row_heights.iter().enumerate() {
        let next = cursor + height;
        if start == row_heights.len() && next > offset {
            start = index;
        }
        if cursor >= offset + viewport_height {
            end = index;
            break;
        }
        cursor = next;
    }
    if start == row_heights.len() {
        start = row_heights.len().saturating_sub(1);
    }
    let start = start.saturating_sub(overscan_rows);
    let end = (end + overscan_rows).min(row_heights.len());
    let top_spacer: f32 = row_heights[..start].iter().sum();
    let bottom_spacer: f32 = row_heights[end..].iter().sum();
    RowWindow {
        range: start..end,
        top_spacer,
        bottom_spacer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Values {
        x: Cell<i32>,
        y: Cell<i32>,
    }
    impl InspectorDomain for Values {
        type Key = &'static str;
        type Dependency = &'static str;
        type Value = i32;
        fn read_row(&self, key: &&str) -> Option<RowState<i32>> {
            Some(RowState {
                value: match *key {
                    "X" => self.x.get(),
                    "Y" => self.y.get(),
                    _ => return None,
                },
            })
        }
    }

    #[test]
    fn collapsed_rows_do_no_work_and_visible_dependencies_are_deduplicated() {
        let values = Values {
            x: Cell::new(10),
            y: Cell::new(42),
        };
        let mut controller = InspectorController::default();
        let changes = ["x", "x"];
        let mut written = Vec::new();
        let mut record =
            |key: &&str, state: &RowState<i32>| written.push((key.to_string(), state.value));
        assert_eq!(
            controller
                .refresh(&values, InspectorChange::Fields(&changes), &mut record)
                .reads,
            0
        );
        controller.set_rows(&[
            RowSpec {
                key: "X",
                dependencies: vec!["x", "permissions"],
            },
            RowSpec {
                key: "Y",
                dependencies: vec!["y", "permissions"],
            },
        ]);
        assert_eq!(
            controller
                .refresh(&values, InspectorChange::AllVisible, &mut record)
                .changed,
            2
        );
        values.x.set(17);
        assert_eq!(
            controller.refresh(&values, InspectorChange::Fields(&changes), &mut record),
            InspectorProjectionWork {
                reads: 1,
                changed: 1
            }
        );
        assert_eq!(
            controller.refresh(
                &values,
                InspectorChange::Fields(&["permissions", "x"]),
                &mut record
            ),
            InspectorProjectionWork {
                reads: 2,
                changed: 0
            }
        );
        controller.set_rows(&[]);
        values.x.set(21);
        assert_eq!(
            controller
                .refresh(&values, InspectorChange::Fields(&changes), &mut record)
                .reads,
            0
        );
        controller.set_rows(&[RowSpec {
            key: "X",
            dependencies: vec!["x"],
        }]);
        assert_eq!(
            controller
                .refresh(&values, InspectorChange::AllVisible, &mut record)
                .changed,
            1
        );
        assert_eq!(
            written,
            [
                ("X".into(), 10),
                ("Y".into(), 42),
                ("X".into(), 17),
                ("X".into(), 21)
            ]
        );
    }

    #[test]
    fn collapse_memory_round_trips_and_tolerates_bad_lines() {
        let mut memory = CollapseMemory::default();
        memory.record("Button", "attributes", false);
        memory.record("Button", "slot", true);
        memory.record("Label", "attributes", true);
        let decoded = CollapseMemory::decode(&memory.encode());
        assert_eq!(decoded, memory);
        assert_eq!(decoded.expanded("Button", "attributes"), Some(false));
        assert_eq!(decoded.expanded("Label", "slot"), None);
        let bad = CollapseMemory::decode("garbage\nButton\tslot\tx\n\tslot\t1\nLabel\tslot\t0\n");
        assert_eq!(bad.expanded("Label", "slot"), Some(false));
        assert_eq!(bad.expanded("Button", "slot"), None);
    }

    #[test]
    fn row_window_covers_viewport_with_overscan_and_spacers() {
        let heights = vec![30.0; 100];
        let window = row_window(&heights, 300.0, 300.0, 2);
        assert_eq!(window.range, 8..22);
        assert_eq!(window.top_spacer, 240.0);
        assert_eq!(window.bottom_spacer, 78.0 * 30.0);
        // 滚到底不越界，空表全占位。
        let tail = row_window(&heights, 99_999.0, 300.0, 0);
        assert_eq!(tail.range.end, 100);
        assert_eq!(tail.bottom_spacer, 0.0);
        assert_eq!(row_window(&[], 0.0, 300.0, 2).range, 0..0);
        // 变高行。
        let varied = row_window(&[10.0, 100.0, 10.0, 100.0], 50.0, 100.0, 0);
        assert_eq!(varied.range, 1..4);
        assert_eq!(varied.top_spacer, 10.0);
    }
}
