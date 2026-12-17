use std::collections::BTreeMap;

use eui::layout::Splitter;
use eui::widgets::ScrollView;
use eui::{Breadcrumb, ContextMenu, MenuItemId, TextInput};
use math::{Rect, Vec2};

use super::dragging::ProjectBrowserDropTarget;
use super::model::{
    ProjectBrowserAction, ProjectBrowserAssetTemplate, ProjectBrowserEntryRef,
    ProjectBrowserLocation, ProjectBrowserState, ProjectBrowserStyle, ProjectBrowserStylePatch,
    SourceData,
};
use super::{BrowserPane, zero_rect};

pub(super) struct ProjectBrowserModel {
    pub(super) sources: BTreeMap<String, SourceData>,
    pub(super) source_order: Vec<String>,
    pub(super) state: ProjectBrowserState,
    pub(super) tree_locations: BTreeMap<String, ProjectBrowserLocation>,
    pub(super) tree_entries: BTreeMap<String, ProjectBrowserEntryRef>,
    pub(super) creation_availability:
        BTreeMap<String, BTreeMap<ProjectBrowserAssetTemplate, Option<String>>>,
    pub(super) file_manager_hosts: BTreeMap<String, (String, u64)>,
}

impl ProjectBrowserModel {
    pub(super) fn new() -> Self {
        Self {
            sources: BTreeMap::new(),
            source_order: Vec::new(),
            state: ProjectBrowserState::default(),
            tree_locations: BTreeMap::new(),
            tree_entries: BTreeMap::new(),
            creation_availability: BTreeMap::new(),
            file_manager_hosts: BTreeMap::new(),
        }
    }
}

pub(super) struct ProjectBrowserGeometry {
    pub(super) bounds: Rect,
    pub(super) source_bounds: Rect,
    pub(super) asset_bounds: Rect,
    pub(super) toolbar_bounds: [Rect; 9],
    pub(super) drop_targets: Vec<ProjectBrowserDropTarget>,
}

impl ProjectBrowserGeometry {
    pub(super) fn new() -> Self {
        Self {
            bounds: zero_rect(),
            source_bounds: zero_rect(),
            asset_bounds: zero_rect(),
            toolbar_bounds: [zero_rect(); 9],
            drop_targets: Vec::new(),
        }
    }
}

pub(super) struct ProjectBrowserStyleState {
    pub(super) style: ProjectBrowserStyle,
    pub(super) patch: ProjectBrowserStylePatch,
    pub(super) theme_managed: bool,
}

impl ProjectBrowserStyleState {
    pub(super) fn new(style: ProjectBrowserStyle) -> Self {
        Self {
            style,
            patch: ProjectBrowserStylePatch::default(),
            theme_managed: true,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum BrowserGestureState {
    Idle,
    PressingToolbar(usize),
}

impl BrowserGestureState {
    pub(super) fn pressed_toolbar(self) -> Option<usize> {
        match self {
            Self::PressingToolbar(index) => Some(index),
            Self::Idle => None,
        }
    }

    pub(super) fn take_pressed_toolbar(&mut self) -> Option<usize> {
        if let Self::PressingToolbar(index) = *self {
            *self = Self::Idle;
            Some(index)
        } else {
            None
        }
    }
}

pub(super) struct ProjectBrowserRename {
    pub(super) input: TextInput,
    pub(super) target: Option<ProjectBrowserEntryRef>,
    pub(super) was_focused: bool,
    pub(super) pane: BrowserPane,
}

impl ProjectBrowserRename {
    pub(super) fn new() -> Self {
        Self {
            input: TextInput::new(),
            target: None,
            was_focused: false,
            pane: BrowserPane::Assets,
        }
    }
}

pub(super) struct ProjectBrowserContextMenu {
    pub(super) menu: ContextMenu,
    pub(super) create: MenuItemId,
    pub(super) create_folder: MenuItemId,
    pub(super) create_items: [MenuItemId; ProjectBrowserAssetTemplate::ALL.len()],
    pub(super) import_3d: MenuItemId,
    pub(super) import_audio: MenuItemId,
    pub(super) import_effect: MenuItemId,
    pub(super) import_package: MenuItemId,
    pub(super) export_package: MenuItemId,
    pub(super) reveal: MenuItemId,
    pub(super) rename: MenuItemId,
    pub(super) delete: MenuItemId,
    pub(super) target: Option<ProjectBrowserEntryRef>,
    pub(super) entries: Vec<ProjectBrowserEntryRef>,
    pub(super) pointer: Option<Vec2>,
}

pub(super) struct ProjectBrowserDragState {
    pub(super) drag: crate::project_drag::ProjectDrag<ProjectBrowserEntryRef, ProjectBrowserAction>,
    pub(super) internal_target: Option<ProjectBrowserEntryRef>,
    pub(super) external_target: Option<String>,
}

impl ProjectBrowserDragState {
    pub(super) fn new() -> Self {
        Self {
            drag: crate::project_drag::ProjectDrag::default(),
            internal_target: None,
            external_target: None,
        }
    }
}

pub(super) struct ProjectBrowserPanes {
    pub(super) splitter: Splitter,
    pub(super) source_width_dirty: bool,
    pub(super) breadcrumb: Breadcrumb,
    pub(super) active_pane: BrowserPane,
    pub(super) hovered_toolbar: Option<usize>,
}

impl ProjectBrowserPanes {
    pub(super) fn source_tree_scroll(&self) -> &ScrollView {
        self.splitter
            .panel(0)
            .expect("ProjectBrowser splitter must contain source panel")
            .content()
            .as_any()
            .downcast_ref::<ScrollView>()
            .expect("ProjectBrowser source panel must contain ScrollView")
    }

    pub(super) fn source_tree_scroll_mut(&mut self) -> &mut ScrollView {
        self.splitter
            .panel_mut(0)
            .expect("ProjectBrowser splitter must contain source panel")
            .content_mut()
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .expect("ProjectBrowser source panel must contain ScrollView")
    }

    pub(super) fn asset_scroll(&self) -> &ScrollView {
        self.splitter
            .panel(1)
            .expect("ProjectBrowser splitter must contain asset panel")
            .content()
            .as_any()
            .downcast_ref::<ScrollView>()
            .expect("ProjectBrowser asset panel must contain ScrollView")
    }

    pub(super) fn asset_scroll_mut(&mut self) -> &mut ScrollView {
        self.splitter
            .panel_mut(1)
            .expect("ProjectBrowser splitter must contain asset panel")
            .content_mut()
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .expect("ProjectBrowser asset panel must contain ScrollView")
    }
}
