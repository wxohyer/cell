//! Domain-neutral placement chosen by a hierarchy tree drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierarchyPlacement {
    Inside,
    Before,
    After,
}
