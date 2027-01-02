use eui::widgets::{ContextMenu, MenuItem, UiPropertyValue};
use eui::{UiAction, UiActionKind, UiActionValue, UiKeypadKey, UiModifiers, WidgetId};
use math::Vec2;

const NAVIGATION: &str = "image-viewport.navigation";

const VIEW_MENU: [(ViewportNavigationAction, &str, &str); 9] = [
    (
        ViewportNavigationAction::FrameSelection,
        "聚焦选中",
        "小键盘 .",
    ),
    (ViewportNavigationAction::FrameAll, "查看全部", "Home"),
    (
        ViewportNavigationAction::LookFrom(ViewportDirection::Front),
        "前视图",
        "小键盘 1",
    ),
    (
        ViewportNavigationAction::LookFrom(ViewportDirection::Back),
        "后视图",
        "Ctrl + 小键盘 1",
    ),
    (
        ViewportNavigationAction::LookFrom(ViewportDirection::Right),
        "右视图",
        "小键盘 3",
    ),
    (
        ViewportNavigationAction::LookFrom(ViewportDirection::Left),
        "左视图",
        "Ctrl + 小键盘 3",
    ),
    (
        ViewportNavigationAction::LookFrom(ViewportDirection::Top),
        "顶视图",
        "小键盘 7",
    ),
    (
        ViewportNavigationAction::LookFrom(ViewportDirection::Bottom),
        "底视图",
        "Ctrl + 小键盘 7",
    ),
    (
        ViewportNavigationAction::ToggleProjection,
        "切换透视／正交",
        "小键盘 5",
    ),
];

fn menu_id(viewport: WidgetId) -> WidgetId {
    WidgetId::new_v5(&viewport, b"image-viewport.view-menu")
}

pub(super) fn view_menu(viewport: WidgetId) -> ContextMenu {
    let mut menu = ContextMenu::themed_with_id(menu_id(viewport));
    menu.set_capture_keyboard(true);
    let items = VIEW_MENU
        .into_iter()
        .map(|(_, label, shortcut)| MenuItem::new(label).with_shortcut(shortcut))
        .collect();
    menu.set_items(items).expect("视角菜单使用固定且唯一的选项");
    menu
}

/// 与坐标系无关的六个标准视角，由预览相机解释。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewportDirection {
    Front,
    Back,
    Right,
    Left,
    Top,
    Bottom,
}

/// 不依赖鼠标或键盘布局的离散视口导航意图。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewportNavigationAction {
    FrameSelection,
    FrameAll,
    LookFrom(ViewportDirection),
    ToggleProjection,
    Opposite,
    StepOrbit(Vec2),
    StepPan(Vec2),
    StepZoom(f32),
    ViewMenu,
    ToggleCamera,
}

impl ViewportNavigationAction {
    pub fn from_ui(action: &UiAction, viewport: WidgetId) -> Option<Self> {
        if action.source != viewport {
            if action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
                && action.source == menu_id(viewport)
            {
                return VIEW_MENU.get(index).map(|(action, _, _)| *action);
            }
            return None;
        }
        if action.kind != UiActionKind::Custom {
            return None;
        }
        let UiActionValue::Property {
            key,
            value: UiPropertyValue::Text(token),
        } = &action.value
        else {
            return None;
        };
        if key != NAVIGATION {
            return None;
        }
        const ACTIONS: [ViewportNavigationAction; 22] = [
            ViewportNavigationAction::FrameSelection,
            ViewportNavigationAction::FrameAll,
            ViewportNavigationAction::LookFrom(ViewportDirection::Front),
            ViewportNavigationAction::LookFrom(ViewportDirection::Back),
            ViewportNavigationAction::LookFrom(ViewportDirection::Right),
            ViewportNavigationAction::LookFrom(ViewportDirection::Left),
            ViewportNavigationAction::LookFrom(ViewportDirection::Top),
            ViewportNavigationAction::LookFrom(ViewportDirection::Bottom),
            ViewportNavigationAction::ToggleProjection,
            ViewportNavigationAction::Opposite,
            ViewportNavigationAction::StepOrbit(Vec2::new(-1., 0.)),
            ViewportNavigationAction::StepOrbit(Vec2::new(1., 0.)),
            ViewportNavigationAction::StepOrbit(Vec2::new(0., -1.)),
            ViewportNavigationAction::StepOrbit(Vec2::new(0., 1.)),
            ViewportNavigationAction::StepPan(Vec2::new(-1., 0.)),
            ViewportNavigationAction::StepPan(Vec2::new(1., 0.)),
            ViewportNavigationAction::StepPan(Vec2::new(0., -1.)),
            ViewportNavigationAction::StepPan(Vec2::new(0., 1.)),
            ViewportNavigationAction::StepZoom(-1.),
            ViewportNavigationAction::StepZoom(1.),
            ViewportNavigationAction::ViewMenu,
            ViewportNavigationAction::ToggleCamera,
        ];
        ACTIONS.into_iter().find(|action| action.token() == *token)
    }

    pub fn to_ui(self, viewport: WidgetId) -> UiAction {
        UiAction::new(viewport, UiActionKind::Custom).with_value(UiActionValue::Property {
            key: NAVIGATION.into(),
            value: UiPropertyValue::Text(self.token().into()),
        })
    }

    fn token(self) -> &'static str {
        use ViewportDirection::{Back, Bottom, Front, Left, Right, Top};
        match self {
            Self::FrameSelection => "frame-selection",
            Self::FrameAll => "frame-all",
            Self::LookFrom(Front) => "front",
            Self::LookFrom(Back) => "back",
            Self::LookFrom(Right) => "right",
            Self::LookFrom(Left) => "left",
            Self::LookFrom(Top) => "top",
            Self::LookFrom(Bottom) => "bottom",
            Self::ToggleProjection => "projection",
            Self::Opposite => "opposite",
            Self::StepOrbit(offset) if offset.x < 0. => "orbit-left",
            Self::StepOrbit(offset) if offset.x > 0. => "orbit-right",
            Self::StepOrbit(offset) if offset.y < 0. => "orbit-up",
            Self::StepOrbit(_) => "orbit-down",
            Self::StepPan(offset) if offset.x < 0. => "pan-left",
            Self::StepPan(offset) if offset.x > 0. => "pan-right",
            Self::StepPan(offset) if offset.y < 0. => "pan-up",
            Self::StepPan(_) => "pan-down",
            Self::StepZoom(step) if step < 0. => "zoom-in",
            Self::StepZoom(_) => "zoom-out",
            Self::ViewMenu => "views",
            Self::ToggleCamera => "camera",
        }
    }

    pub(super) fn from_keypad(key: UiKeypadKey, mods: UiModifiers, repeat: bool) -> Option<Self> {
        use UiKeypadKey::{Add, Decimal, Digit, Subtract};
        use ViewportDirection::{Back, Bottom, Front, Left, Right, Top};
        if mods.alt || mods.shift || mods.command {
            return None;
        }
        let step = match key {
            Digit(2) => Vec2::new(0., 1.),
            Digit(4) => Vec2::new(-1., 0.),
            Digit(6) => Vec2::new(1., 0.),
            Digit(8) => Vec2::new(0., -1.),
            _ => {
                return match (key, mods.control, repeat) {
                    (Add, false, _) => Some(Self::StepZoom(-1.)),
                    (Subtract, false, _) => Some(Self::StepZoom(1.)),
                    (Decimal, false, false) => Some(Self::FrameSelection),
                    (Digit(0), false, false) => Some(Self::ToggleCamera),
                    (Digit(1), false, false) => Some(Self::LookFrom(Front)),
                    (Digit(1), true, false) => Some(Self::LookFrom(Back)),
                    (Digit(3), false, false) => Some(Self::LookFrom(Right)),
                    (Digit(3), true, false) => Some(Self::LookFrom(Left)),
                    (Digit(5), false, false) => Some(Self::ToggleProjection),
                    (Digit(7), false, false) => Some(Self::LookFrom(Top)),
                    (Digit(7), true, false) => Some(Self::LookFrom(Bottom)),
                    (Digit(9), false, false) => Some(Self::Opposite),
                    _ => None,
                };
            }
        };
        Some(if mods.control {
            Self::StepPan(step)
        } else {
            Self::StepOrbit(step)
        })
    }
}
