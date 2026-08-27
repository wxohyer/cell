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
pub(crate) mod metrics;
pub mod panel;
pub mod size_box;
pub mod uniform_grid;
pub mod vbox;
pub mod wrap_box;

pub use canvas::{Canvas, CanvasTransform};
pub use container::ContainerStyle;
pub use dock::{DockItem, DockPanel, DockPanelStyle, DockRegion, DockSize};
pub use grid::{GridChildren, GridChildrenMut, GridPanel};
pub use hbox::HBox;
pub use panel::{Panel, PanelStyle};
pub use size_box::SizeBox;
pub use uniform_grid::{UniformGridChildren, UniformGridChildrenMut, UniformGridPanel};
pub use vbox::VBox;
pub use wrap_box::WrapBox;
