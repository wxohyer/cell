use std::cell::RefCell;
use std::rc::Rc;

use math::{Rect, UiMesh, Vec2};

use super::button::{Button, ButtonEvent};
use super::checkbox::{Checkbox, CheckboxEvent};
use super::context_menu::{ContextMenu, ContextMenuEvent};
use super::panel::Panel;
use super::radio_button::{RadioButton, RadioButtonEvent};
use super::slider::{Slider, SliderResponse};
use super::text_input::{TextInput, TextInputEvent};
use super::widget::{PointerState, TextEditState, Widget, WidgetId, WidgetInteraction};
use super::window::{Window, WindowEvent};
use crate::font::{FontAtlas, SharedFontAtlas};
use crate::renderer::Renderer;

/// UI 场景：保存根节点和共享字体图集，负责驱动布局与绘制
pub struct UiScene {
    root: Panel,
    font: SharedFontAtlas,
    focused: Option<WidgetId>,
    cached_mesh: UiMesh,
    dirty: bool,
    last_size: Option<Vec2>,
}

/// 输入状态：由外部系统在每一帧构造，包含指针与键盘信息
#[derive(Clone, Debug, Default)]
pub struct UiInput {
    pub pointer: Option<PointerState>,
    pub pointer_pressed: bool,
    pub activate: bool,
    pub text_edit: Option<TextEditState>,
}

/// 输出结果：封装渲染所需的 Mesh 以及各类控件事件
#[derive(Clone, Debug, Default)]
pub struct UiFrame {
    pub mesh: UiMesh,
    pub button_events: Vec<(WidgetId, ButtonEvent)>,
    pub slider_events: Vec<(WidgetId, SliderResponse)>,
    pub checkbox_events: Vec<(WidgetId, CheckboxEvent)>,
    pub radio_button_events: Vec<(WidgetId, RadioButtonEvent)>,
    pub text_input_events: Vec<(WidgetId, TextInputEvent)>,
    pub context_menu_events: Vec<(WidgetId, ContextMenuEvent)>,
    pub window_events: Vec<(WidgetId, WindowEvent)>,
}

impl UiScene {
    /// 使用默认字体创建场景
    pub fn new(root: Panel) -> Self {
        Self::with_shared_font(root, FontAtlas::default_shared())
    }

    /// 传入独立字体实例创建场景
    pub fn with_font(root: Panel, font: FontAtlas) -> Self {
        Self::with_shared_font(root, Rc::new(RefCell::new(font)))
    }

    /// 传入共享字体（常用于多场景共用）
    pub fn with_shared_font(root: Panel, font: SharedFontAtlas) -> Self {
        Self {
            root,
            font,
            focused: None,
            cached_mesh: UiMesh::default(),
            dirty: true,
            last_size: None,
        }
    }

    pub fn root(&self) -> &Panel {
        &self.root
    }

    pub fn root_mut(&mut self) -> &mut Panel {
        &mut self.root
    }

    pub fn font_atlas(&self) -> SharedFontAtlas {
        self.font.clone()
    }

    /// 运行一次布局，并返回最终合成好的 Mesh
    pub fn render(&mut self, size: Vec2) -> UiMesh {
        if self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true)
        {
            self.dirty = true;
            self.last_size = Some(size);
        }
        self.root.layout(Vec2::new(0.0, 0.0), size);
        if self.root.is_dirty() {
            self.dirty = true;
        }
        self.render_after_layout()
    }

    /// 根据输入状态驱动控件交互并输出渲染结果
    pub fn update(&mut self, size: Vec2, input: UiInput) -> UiFrame {
        if self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true)
        {
            self.dirty = true;
            self.last_size = Some(size);
        }
        self.root.layout(Vec2::new(0.0, 0.0), size);
        if self.root.is_dirty() {
            self.dirty = true;
        }

        if let Some(focused) = self.focused {
            if !widget_exists(self.root(), focused) {
                self.focused = None;
                self.dirty = true;
            }
        }

        if input.pointer_pressed {
            if let Some(pointer) = input.pointer {
                self.focused = hit_test_widget(self.root(), pointer.position);
            } else {
                self.focused = None;
            }
            self.dirty = true;
        }

        let mut frame = UiFrame::default();
        let mut focus_request = None;
        let focused_id = self.focused;

        update_widget_interactions(
            self.root_mut(),
            input.pointer,
            focused_id,
            input.activate,
            input.text_edit.as_ref(),
            &mut frame,
            &mut focus_request,
        );

        if let Some(requested) = focus_request {
            self.focused = Some(requested);
            self.dirty = true;
        }

        frame.mesh = self.render_after_layout();
        frame
    }

    fn render_after_layout(&mut self) -> UiMesh {
        let mut font = self.font.borrow_mut();
        if self.root.is_dirty() {
            self.dirty = true;
        }
        if !self.dirty {
            return self.cached_mesh.clone();
        }

        let mut renderer = Renderer::new(&mut font);
        self.root.render(&mut renderer);
        let mesh = renderer.into_mesh();
        self.root.mark_clean();
        self.cached_mesh = mesh.clone();
        self.dirty = false;
        mesh
    }
}

fn update_widget_interactions(
    widget: &mut dyn Widget,
    pointer: Option<PointerState>,
    focused: Option<WidgetId>,
    activate: bool,
    text_edit: Option<&TextEditState>,
    frame: &mut UiFrame,
    focus_request: &mut Option<WidgetId>,
) {
    let widget_id = widget.id();
    let is_focused = focused == Some(widget_id);

    if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
        let event = button.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != ButtonEvent::None {
            frame.button_events.push((widget_id, event));
        }
    } else if let Some(checkbox) = widget.as_any_mut().downcast_mut::<Checkbox>() {
        let event = checkbox.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != CheckboxEvent::None {
            frame.checkbox_events.push((widget_id, event));
        }
    } else if let Some(slider) = widget.as_any_mut().downcast_mut::<Slider>() {
        let response = slider.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            activate: activate && is_focused,
            text_edit: None,
        });
        if response.changed || response.drag_started || response.drag_ended {
            frame.slider_events.push((widget_id, response));
        }
    } else if let Some(radio) = widget.as_any_mut().downcast_mut::<RadioButton>() {
        let event = radio.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != RadioButtonEvent::None {
            frame.radio_button_events.push((widget_id, event));
        }
    } else if let Some(window) = widget.as_any_mut().downcast_mut::<Window>() {
        let event = window.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            activate: activate && is_focused,
            text_edit: None,
        });
        if !event.is_empty() {
            frame.window_events.push((widget_id, event));
        }
        if window.is_open() && !window.is_collapsed() {
            for child in window.content_mut().children_mut() {
                update_widget_interactions(
                    child.as_mut(),
                    pointer,
                    focused,
                    activate,
                    text_edit,
                    frame,
                    focus_request,
                );
            }
        }
    } else if let Some(text_input) = widget.as_any_mut().downcast_mut::<TextInput>() {
        let event = text_input.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            activate: activate && is_focused,
            text_edit: if is_focused { text_edit.cloned() } else { None },
        });
        if event.changed || event.submitted || event.focus_requested {
            frame.text_input_events.push((widget_id, event));
        }
        if event.focus_requested {
            *focus_request = Some(widget_id);
        }
    } else if let Some(context_menu) = widget.as_any_mut().downcast_mut::<ContextMenu>() {
        if context_menu.is_visible() {
            let event = context_menu.update_interaction(WidgetInteraction {
                pointer,
                focus: is_focused,
                activate: activate && is_focused,
                text_edit: None,
            });
            if event.highlighted.is_some() || event.selected.is_some() || event.dismissed {
                frame.context_menu_events.push((widget_id, event));
            }
        }
    }

    if let Some(panel) = widget.as_any_mut().downcast_mut::<Panel>() {
        for child in panel.children_mut() {
            update_widget_interactions(
                child.as_mut(),
                pointer,
                focused,
                activate,
                text_edit,
                frame,
                focus_request,
            );
        }
    }
}

fn widget_exists(widget: &dyn Widget, id: WidgetId) -> bool {
    if let Some(window) = widget.as_any().downcast_ref::<Window>() {
        if !window.is_open() {
            return false;
        }
        if window.id() == id {
            return true;
        }
        if !window.is_collapsed() {
            for child in window.content().children() {
                if widget_exists(child.as_ref(), id) {
                    return true;
                }
            }
        }
        return false;
    }

    if widget.id() == id {
        return true;
    }

    if let Some(panel) = widget.as_any().downcast_ref::<Panel>() {
        for child in panel.children() {
            if widget_exists(child.as_ref(), id) {
                return true;
            }
        }
    }

    false
}

fn hit_test_widget(widget: &dyn Widget, position: Vec2) -> Option<WidgetId> {
    if let Some(window) = widget.as_any().downcast_ref::<Window>() {
        if !window.is_open() {
            return None;
        }
        if !window.is_collapsed() && rect_contains(window.content_bounds(), position) {
            for child in window.content().children().iter().rev() {
                if let Some(id) = hit_test_widget(child.as_ref(), position) {
                    return Some(id);
                }
            }
        }
        if rect_contains(window.bounds(), position) {
            return Some(window.id());
        }
        return None;
    }

    let bounds = widget.bounds();
    if !rect_contains(bounds, position) {
        return None;
    }

    if let Some(context_menu) = widget.as_any().downcast_ref::<ContextMenu>() {
        if !context_menu.is_visible() {
            return None;
        }
    }

    if let Some(panel) = widget.as_any().downcast_ref::<Panel>() {
        for child in panel.children().iter().rev() {
            if let Some(id) = hit_test_widget(child.as_ref(), position) {
                return Some(id);
            }
        }
    }

    Some(widget.id())
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
