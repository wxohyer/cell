use eui::{
    FrameContainer, GridPanel, HBox, Modal, Panel, SizeBox, UniformGridPanel, VBox, Widget,
    WidgetId, Window, WrapBox,
};

pub(crate) fn find_widget_mut<'a>(
    widget: &'a mut dyn Widget,
    id: WidgetId,
) -> Option<&'a mut dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }

    if widget.as_any().is::<Window>() {
        let window = widget.as_any_mut().downcast_mut::<Window>().unwrap();
        if window.is_open() && !window.is_collapsed() {
            for child in window.content_mut().children_mut() {
                if let Some(found) = find_widget_mut(child.as_mut(), id) {
                    return Some(found);
                }
            }
        }
        return None;
    } else if widget.as_any().is::<Modal>() {
        let modal = widget.as_any_mut().downcast_mut::<Modal>().unwrap();
        if modal.is_visible() {
            if let Some(found) = find_widget_mut(modal.content_mut().as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<Panel>() {
        let panel = widget.as_any_mut().downcast_mut::<Panel>().unwrap();
        for child in panel.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<VBox>() {
        let vbox = widget.as_any_mut().downcast_mut::<VBox>().unwrap();
        for child in vbox.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<HBox>() {
        let hbox = widget.as_any_mut().downcast_mut::<HBox>().unwrap();
        for child in hbox.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<WrapBox>() {
        let wrap = widget.as_any_mut().downcast_mut::<WrapBox>().unwrap();
        for child in wrap.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<FrameContainer>() {
        let frame = widget
            .as_any_mut()
            .downcast_mut::<FrameContainer>()
            .unwrap();
        if let Some(found) = find_widget_mut(frame.content_mut().as_mut(), id) {
            return Some(found);
        }
        return None;
    } else if widget.as_any().is::<GridPanel>() {
        let grid = widget.as_any_mut().downcast_mut::<GridPanel>().unwrap();
        for child in grid.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<UniformGridPanel>() {
        let uniform = widget
            .as_any_mut()
            .downcast_mut::<UniformGridPanel>()
            .unwrap();
        for child in uniform.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<SizeBox>() {
        let size_box = widget.as_any_mut().downcast_mut::<SizeBox>().unwrap();
        if let Some(child) = size_box.child_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    }

    None
}
