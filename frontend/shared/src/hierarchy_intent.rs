//! 层级树拖放使用的领域无关放置位置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierarchyPlacement {
    Inside,
    Before,
    After,
}
