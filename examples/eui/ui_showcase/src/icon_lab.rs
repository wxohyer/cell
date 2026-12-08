//! 图标实验室展示模块门面：定义常量、场景枚举与 IconLab 结构，并拆分视图逻辑、Widget 实现与单元测试子模块。

//! Native acceptance page for the shared icon resource path.
//!
//! The surrounding Showcase Panel owns scrolling. This widget owns presentation
//! and fixtures only; registry, rasterization and atlas preparation remain shared.
use std::{any::Any, collections::BTreeSet, sync::Arc};

use cell_icons::{
    ColorMode, IconDescriptor, IconPack, IconRef, IconRegistry, IconSize, RegistryLimits,
    SourceKind,
};
use eui::widgets::{
    Collapse, CollapseItem, Menu, MenuEntry, MenuMode, NavigationMenuItem, NavigationSubMenu,
    TreeNode, TreeNodeIcon, TreeView,
};
use eui::{
    Button, ButtonStyle, Icon, Label, LabelStyle, LayoutConstraints, Renderer, Select,
    SelectOption, SharedIconResources, TabPage, TabView, TextInput, Theme, UiAction, UiActionKind,
    Widget, WidgetId, WidgetInvalidation,
};
use eui_components::{
    ActivityBar, ActivityIcon, ActivityItem, SideBarHost, SideBarPage, Workbench, WorkbenchChrome,
    WorkbenchRegion, WorkbenchStylePatch,
};
use math::{Rect, Vec2};

const LIVE: IconRef = IconRef::from_static("icon-lab/state/live");
const MISSING: IconRef = IconRef::from_static("icon-lab/state/missing");
const COLOR: IconRef = IconRef::from_static("test/color/sample");
const BITMAP: IconRef = IconRef::from_static("test/bitmap/sample");
const MASK: IconRef = IconRef::from_static("test/mask/sample");
const SAVE: IconRef = IconRef::from_static("cell/actions/save");
const FOLDER: IconRef = IconRef::from_static("cell/navigation/folder-open");
const SETTINGS: IconRef = IconRef::from_static("cell/editor/settings");
const SIZES: [IconSize; 4] = [IconSize::Sm, IconSize::Md, IconSize::Lg, IconSize::Xl];
const TITLE: usize = 0;
const INTRO: usize = 1;
const CATALOG: usize = 2;
const DETAIL: usize = 3;
const KEY: usize = 4;
const META: usize = 5;
const SOURCE: usize = 6;
const SAMPLES: usize = 7;
const WORKSPACE: usize = 8;
const MOVE_HINT: usize = 9;
const ERRORS: usize = 10;
const STATUS: usize = 11;
const STATS: usize = 12;
const STATS_HINT: usize = 13;
const MENU_COLLAPSE: usize = 14;
const MENU_HINT: usize = 15;
// Reserve enough room for both Collapse bodies so toggling does not move the
// Workbench or the final acceptance buttons during pointer interaction.
const MENU_COLLAPSE_HEIGHT: f32 = 248.0;

struct CatalogItem {
    descriptor: IconDescriptor,
    icon: Icon,
    button: Button,
}

#[derive(Clone, Copy)]
enum Scenario {
    Missing,
    Clear,
    Duplicate,
    Invalid,
    Replace,
    Budget,
    Restore,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Primary,
    Secondary,
    Panel,
}

impl Slot {
    const ALL: [Self; 3] = [Self::Primary, Self::Secondary, Self::Panel];
    fn name(self) -> &'static str {
        match self {
            Self::Primary => "Primary",
            Self::Secondary => "Secondary",
            Self::Panel => "Panel",
        }
    }
}

pub struct IconLab {
    id: WidgetId,
    bounds: Rect,
    resources: SharedIconResources,
    theme: Theme,
    dpr: f32,
    size: IconSize,
    selected: Option<IconRef>,
    search: TextInput,
    category: Select,
    menu_gallery: Button,
    function_gallery: Button,
    size_buttons: Vec<(IconSize, Button)>,
    catalog: Vec<CatalogItem>,
    visible: Vec<usize>,
    labels: Vec<Label>,
    preview: Icon,
    sizes_preview: Vec<Icon>,
    copy_buttons: Vec<Button>,
    tree: TreeView,
    tabs: TabView,
    activity: ActivityBar,
    menu: Menu,
    collapse: Collapse,
    workbench: Workbench,
    move_buttons: Vec<(Slot, Button)>,
    scenarios: Vec<(Scenario, Button)>,
    refresh: Button,
    repeat: Button,
    copy_text: Option<String>,
    replacement_is_bitmap: bool,
    dirty: bool,
}


mod lab_methods;
mod widget_impl;

use widget_impl::{build_workbench, host, host_mut, live_pack, place, short_text};

#[cfg(test)]
mod tests;
