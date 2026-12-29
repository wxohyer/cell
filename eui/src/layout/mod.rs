//! EUI 布局容器集合。
//!
//! 这里的类型主要负责测量子节点、分配矩形区域，以及维护裁剪、滚动和分割线。
//! 背景、描边、阴影等视觉装饰应通过 `Frame` 或 `FrameContainer` 组合完成。

pub mod canvas;
pub mod container;
pub mod dock;
pub mod grid;
pub mod hbox;
pub mod linear;
pub mod linear_slot;
pub(crate) mod metrics;
pub mod panel;
pub mod positioned;
mod requests;
pub mod size_box;
pub mod slot;
pub mod splitter;
pub mod uniform_grid;
pub mod vbox;
pub mod visibility;
pub mod wrap_box;

pub use canvas::{Canvas, CanvasSlot, CanvasTransform};
pub use container::ContainerStyle;
pub use dock::{DockItem, DockPanel, DockPanelStyle, DockRegion, DockSize};
pub use grid::{GridChildren, GridChildrenMut, GridPanel};
pub use hbox::HBox;
pub use linear_slot::{LinearDistribution, LinearSlot};
pub use panel::{Panel, PanelStyle};
pub use positioned::{AnchorPanel, OverlayPanel};
pub use requests::layout_request_affects_region;
pub(crate) use requests::{
    collect_subtree_layout_dirty, descendant_needs_layout, layout_request_affects_subtree,
    with_layout_request_paths, with_subtree_layout_dirty,
};
pub use size_box::SizeBox;
pub use slot::{
    Align, AnchorAxis, AnchorSlot, Insets, ItemLayout, LayoutError, LayoutLength, LayoutSize,
    LayoutSupport, MeasureInput, OverlaySlot, SizeLimits,
};
pub use splitter::{
    Splitter, SplitterCollapseIconMode, SplitterError, SplitterOrientation, SplitterPanel,
    SplitterPanelConfig, SplitterSize, SplitterStyle,
};
pub use uniform_grid::{UniformGridChildren, UniformGridChildrenMut, UniformGridPanel};
pub use vbox::VBox;
pub use visibility::Visibility;
pub use wrap_box::WrapBox;
