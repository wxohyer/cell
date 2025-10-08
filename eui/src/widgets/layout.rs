use std::slice::{Iter, IterMut};

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetRef};
use crate::frame::Shadow;
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug)]
pub struct ContainerStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
}

impl Default for ContainerStyle {
    fn default() -> Self {
        Self {
            background: None,
            border_color: None,
            border_width: 0.0,
            corner_radii: CornerRadii::same(8.0),
            shadow: None,
        }
    }
}

fn draw_container_background(renderer: &mut Renderer, bounds: Rect, style: &ContainerStyle) {
    let border = style
        .border_color
        .map(|color| StrokeStyle::new(color, style.border_width));
    renderer.draw_rounded_rect_with_shadow(
        bounds,
        style.corner_radii,
        style.background,
        border,
        style.shadow,
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Orientation {
    Vertical,
    Horizontal,
}

struct LinearPanel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    style: ContainerStyle,
    padding: Vec2,
    spacing: f32,
    bounds: Rect,
    orientation: Orientation,
    dirty: bool,
}

impl LinearPanel {
    fn new(orientation: Orientation, style: ContainerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: Vec2::splat(12.0),
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            orientation,
            dirty: true,
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        self.dirty = true;
        id
    }

    fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        self.dirty = true;
        id
    }

    fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
        &mut self.children
    }

    fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }

    fn style(&self) -> &ContainerStyle {
        &self.style
    }

    fn style_mut(&mut self) -> &mut ContainerStyle {
        self.dirty = true;
        &mut self.style
    }

    fn padding(&self) -> Vec2 {
        self.padding
    }

    fn set_padding(&mut self, padding: Vec2) {
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    fn spacing(&self) -> f32 {
        self.spacing
    }

    fn set_spacing(&mut self, spacing: f32) {
        if (self.spacing - spacing).abs() > f32::EPSILON {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let mut main: f32 = 0.0;
        let mut cross: f32 = 0.0;
        let mut count = 0usize;

        for child in &self.children {
            let pref = child.preferred_size();
            match self.orientation {
                Orientation::Vertical => {
                    main += pref.y;
                    cross = cross.max(pref.x);
                }
                Orientation::Horizontal => {
                    main += pref.x;
                    cross = cross.max(pref.y);
                }
            }
            count += 1;
        }

        if count > 1 {
            main += self.spacing * (count as f32 - 1.0);
        }

        match self.orientation {
            Orientation::Vertical => {
                Vec2::new(cross + self.padding.x * 2.0, main + self.padding.y * 2.0)
            }
            Orientation::Horizontal => {
                Vec2::new(main + self.padding.x * 2.0, cross + self.padding.y * 2.0)
            }
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let mut cursor = content_origin;
        let mut last_end = content_origin;
        let mut max_cross: f32 = 0.0;

        let available_cross = match self.orientation {
            Orientation::Vertical => (max_size.x - self.padding.x * 2.0).max(0.0),
            Orientation::Horizontal => (max_size.y - self.padding.y * 2.0).max(0.0),
        };

        for child in self.children.iter_mut() {
            let pref = child.preferred_size();
            let child_origin;
            let child_max;
            match self.orientation {
                Orientation::Vertical => {
                    child_origin = Vec2::new(content_origin.x, cursor.y);
                    child_max = Vec2::new(available_cross, pref.y);
                }
                Orientation::Horizontal => {
                    child_origin = Vec2::new(cursor.x, content_origin.y);
                    child_max = Vec2::new(pref.x, available_cross);
                }
            }

            child.layout(child_origin, child_max);
            let bounds = child.bounds();
            match self.orientation {
                Orientation::Vertical => {
                    cursor.y = bounds.max.y + self.spacing;
                    last_end = Vec2::new(bounds.max.x, bounds.max.y);
                    max_cross = max_cross.max(bounds.width());
                }
                Orientation::Horizontal => {
                    cursor.x = bounds.max.x + self.spacing;
                    last_end = Vec2::new(bounds.max.x, bounds.max.y);
                    max_cross = max_cross.max(bounds.height());
                }
            }
        }

        match self.orientation {
            Orientation::Vertical => {
                let used_main = if self.children.is_empty() {
                    0.0
                } else {
                    last_end.y - content_origin.y
                };
                let width = (max_cross + self.padding.x * 2.0).clamp(0.0, max_size.x);
                let height = (used_main + self.padding.y * 2.0).clamp(0.0, max_size.y);
                self.bounds =
                    Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
            }
            Orientation::Horizontal => {
                let used_main = if self.children.is_empty() {
                    0.0
                } else {
                    last_end.x - content_origin.x
                };
                let width = (used_main + self.padding.x * 2.0).clamp(0.0, max_size.x);
                let height = (max_cross + self.padding.y * 2.0).clamp(0.0, max_size.y);
                self.bounds =
                    Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
            }
        }

        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.style.background.is_some()
            || self.style.border_color.is_some()
            || self.style.shadow.is_some()
        {
            draw_container_background(renderer, self.bounds, &self.style);
        }

        for child in &self.children {
            child.render(renderer);
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.is_dirty())
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

macro_rules! impl_linear_widget {
    ($name:ident, $orientation:expr) => {
        pub struct $name {
            inner: LinearPanel,
        }

        impl $name {
            pub fn new(style: ContainerStyle) -> Self {
                Self {
                    inner: LinearPanel::new($orientation, style),
                }
            }

            pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
                self.inner.push(widget)
            }

            pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
                self.inner.add_child(widget)
            }

            pub fn children(&self) -> &[WidgetRef] {
                self.inner.children()
            }

            pub fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
                self.inner.children_mut()
            }

            pub fn style(&self) -> &ContainerStyle {
                self.inner.style()
            }

            pub fn style_mut(&mut self) -> &mut ContainerStyle {
                self.inner.style_mut()
            }

            pub fn padding(&self) -> Vec2 {
                self.inner.padding()
            }

            pub fn set_padding(&mut self, padding: Vec2) {
                self.inner.set_padding(padding);
            }

            pub fn spacing(&self) -> f32 {
                self.inner.spacing()
            }

            pub fn set_spacing(&mut self, spacing: f32) {
                self.inner.set_spacing(spacing);
            }

            pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
                self.inner.child_mut(id)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new(ContainerStyle::default())
            }
        }

        impl Widget for $name {
            fn id(&self) -> WidgetId {
                self.inner.id()
            }

            fn preferred_size(&self) -> Vec2 {
                self.inner.preferred_size()
            }

            fn layout(&mut self, origin: Vec2, max_size: Vec2) {
                self.inner.layout(origin, max_size);
            }

            fn bounds(&self) -> Rect {
                self.inner.bounds()
            }

            fn render(&self, renderer: &mut Renderer) {
                self.inner.render(renderer);
            }

            fn is_dirty(&self) -> bool {
                self.inner.is_dirty()
            }

            fn mark_clean(&mut self) {
                self.inner.mark_clean();
            }

            fn as_any(&self) -> &dyn std::any::Any {
                self.inner.as_any()
            }

            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self.inner.as_any_mut()
            }
        }
    };
}

impl_linear_widget!(VBox, Orientation::Vertical);
impl_linear_widget!(HBox, Orientation::Horizontal);

pub struct WrapBox {
    id: WidgetId,
    children: Vec<WidgetRef>,
    style: ContainerStyle,
    padding: Vec2,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
}

impl WrapBox {
    pub fn new(style: ContainerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: Vec2::splat(12.0),
            spacing: Vec2::new(8.0, 8.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        self.dirty = true;
        id
    }

    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        self.dirty = true;
        id
    }

    pub fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
        &mut self.children
    }

    pub fn style(&self) -> &ContainerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ContainerStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn padding(&self) -> Vec2 {
        self.padding
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn spacing(&self) -> Vec2 {
        self.spacing
    }

    pub fn set_spacing(&mut self, spacing: Vec2) {
        if (self.spacing.x - spacing.x).abs() > f32::EPSILON
            || (self.spacing.y - spacing.y).abs() > f32::EPSILON
        {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }
}

impl Default for WrapBox {
    fn default() -> Self {
        Self::new(ContainerStyle::default())
    }
}

impl Widget for WrapBox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.children.is_empty() {
            return Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0);
        }

        let mut row_width: f32 = 0.0;
        let mut row_height: f32 = 0.0;

        for (index, child) in self.children.iter().enumerate() {
            let pref = child.preferred_size();
            if index > 0 {
                row_width += self.spacing.x;
            }
            row_width += pref.x;
            row_height = row_height.max(pref.y);
        }

        Vec2::new(
            row_width + self.padding.x * 2.0,
            row_height + self.padding.y * 2.0,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let max_line_width = (max_size.x - self.padding.x * 2.0).max(0.0);
        let mut cursor = content_origin;
        let mut line_height: f32 = 0.0;
        let mut max_x = content_origin.x;
        let mut max_y = content_origin.y;

        for child in self.children.iter_mut() {
            let pref = child.preferred_size();
            let line_limit = if max_line_width > 0.0 {
                max_line_width
            } else {
                pref.x
            };
            if cursor.x > content_origin.x && cursor.x + pref.x > content_origin.x + line_limit {
                cursor.x = content_origin.x;
                cursor.y += line_height + self.spacing.y;
                line_height = 0.0;
            }

            let child_width = pref.x.min(line_limit);
            child.layout(cursor, Vec2::new(child_width, pref.y));
            let bounds = child.bounds();
            cursor.x = bounds.max.x + self.spacing.x;
            line_height = line_height.max(bounds.height());
            max_x = max_x.max(bounds.max.x);
            max_y = max_y.max(bounds.max.y);
        }

        let used_width = if self.children.is_empty() {
            0.0
        } else {
            (max_x - content_origin.x).max(0.0)
        };
        let used_height = if self.children.is_empty() {
            0.0
        } else {
            (max_y - content_origin.y).max(0.0)
        };

        let width = (used_width + self.padding.x * 2.0).clamp(0.0, max_size.x);
        let height = (used_height + self.padding.y * 2.0).clamp(0.0, max_size.y);
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.style.background.is_some()
            || self.style.border_color.is_some()
            || self.style.shadow.is_some()
        {
            draw_container_background(renderer, self.bounds, &self.style);
        }
        for child in &self.children {
            child.render(renderer);
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.is_dirty())
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub struct GridChild {
    widget: WidgetRef,
    row: usize,
    column: usize,
}

pub struct GridChildren<'a> {
    iter: Iter<'a, GridChild>,
}

impl<'a> Iterator for GridChildren<'a> {
    type Item = &'a WidgetRef;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|child| &child.widget)
    }
}

impl<'a> DoubleEndedIterator for GridChildren<'a> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|child| &child.widget)
    }
}

pub struct GridChildrenMut<'a> {
    iter: IterMut<'a, GridChild>,
}

impl<'a> Iterator for GridChildrenMut<'a> {
    type Item = &'a mut WidgetRef;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|child| &mut child.widget)
    }
}

impl<'a> DoubleEndedIterator for GridChildrenMut<'a> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|child| &mut child.widget)
    }
}

pub struct GridPanel {
    id: WidgetId,
    children: Vec<GridChild>,
    style: ContainerStyle,
    padding: Vec2,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
}

impl GridPanel {
    pub fn new(style: ContainerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: Vec2::splat(12.0),
            spacing: Vec2::new(12.0, 12.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn add_child<W: Widget + 'static>(
        &mut self,
        widget: W,
        row: usize,
        column: usize,
    ) -> WidgetId {
        let id = widget.id();
        self.children.push(GridChild {
            widget: Box::new(widget),
            row,
            column,
        });
        self.dirty = true;
        id
    }

    pub fn add_child_box(&mut self, widget: WidgetRef, row: usize, column: usize) -> WidgetId {
        let id = widget.id();
        self.children.push(GridChild {
            widget,
            row,
            column,
        });
        self.dirty = true;
        id
    }

    pub fn children(&self) -> GridChildren<'_> {
        GridChildren {
            iter: self.children.iter(),
        }
    }

    pub fn children_mut(&mut self) -> GridChildrenMut<'_> {
        GridChildrenMut {
            iter: self.children.iter_mut(),
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.widget.id() == id)
            .map(|child| child.widget.as_mut())
    }

    pub fn style(&self) -> &ContainerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ContainerStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn set_spacing(&mut self, spacing: Vec2) {
        if (self.spacing.x - spacing.x).abs() > f32::EPSILON
            || (self.spacing.y - spacing.y).abs() > f32::EPSILON
        {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    fn row_column_count(&self) -> (usize, usize) {
        let mut max_row = 0usize;
        let mut max_col = 0usize;
        for child in &self.children {
            max_row = max_row.max(child.row);
            max_col = max_col.max(child.column);
        }
        if self.children.is_empty() {
            (0, 0)
        } else {
            (max_row + 1, max_col + 1)
        }
    }
}

impl Default for GridPanel {
    fn default() -> Self {
        Self::new(ContainerStyle::default())
    }
}

impl Widget for GridPanel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let (rows, columns) = self.row_column_count();
        if rows == 0 || columns == 0 {
            return Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0);
        }

        let mut column_widths = vec![0.0_f32; columns];
        let mut row_heights = vec![0.0_f32; rows];

        for child in &self.children {
            let pref = child.widget.preferred_size();
            column_widths[child.column] = column_widths[child.column].max(pref.x);
            row_heights[child.row] = row_heights[child.row].max(pref.y);
        }

        let width: f32 = column_widths.iter().sum::<f32>()
            + self.spacing.x * (columns.saturating_sub(1) as f32)
            + self.padding.x * 2.0;
        let height: f32 = row_heights.iter().sum::<f32>()
            + self.spacing.y * (rows.saturating_sub(1) as f32)
            + self.padding.y * 2.0;
        Vec2::new(width, height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let (rows, columns) = self.row_column_count();
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let content_size = Vec2::new(
            (max_size.x - self.padding.x * 2.0).max(0.0),
            (max_size.y - self.padding.y * 2.0).max(0.0),
        );

        let mut column_widths = vec![0.0_f32; columns.max(1)];
        let mut row_heights = vec![0.0_f32; rows.max(1)];

        for child in &self.children {
            let pref = child.widget.preferred_size();
            if !column_widths.is_empty() {
                column_widths[child.column] = column_widths[child.column].max(pref.x);
            }
            if !row_heights.is_empty() {
                row_heights[child.row] = row_heights[child.row].max(pref.y);
            }
        }

        let total_pref_width: f32 = column_widths.iter().sum::<f32>()
            + if columns > 0 {
                self.spacing.x * (columns - 1) as f32
            } else {
                0.0
            };
        let total_pref_height: f32 = row_heights.iter().sum::<f32>()
            + if rows > 0 {
                self.spacing.y * (rows - 1) as f32
            } else {
                0.0
            };

        let width_scale = if total_pref_width > content_size.x && total_pref_width > 0.0 {
            content_size.x / total_pref_width
        } else {
            1.0
        };
        let height_scale = if total_pref_height > content_size.y && total_pref_height > 0.0 {
            content_size.y / total_pref_height
        } else {
            1.0
        };

        for width in &mut column_widths {
            *width *= width_scale;
        }
        for height in &mut row_heights {
            *height *= height_scale;
        }

        let mut column_offsets = Vec::with_capacity(columns);
        let mut acc = 0.0;
        for (index, width) in column_widths.iter().enumerate() {
            if index > 0 {
                acc += self.spacing.x;
            }
            column_offsets.push(acc);
            acc += *width;
        }

        let mut row_offsets = Vec::with_capacity(rows);
        let mut acc_y = 0.0;
        for (index, height) in row_heights.iter().enumerate() {
            if index > 0 {
                acc_y += self.spacing.y;
            }
            row_offsets.push(acc_y);
            acc_y += *height;
        }

        let mut max_x = content_origin.x;
        let mut max_y = content_origin.y;

        for child in &mut self.children {
            if columns == 0 || rows == 0 {
                continue;
            }
            let offset_x = column_offsets[child.column];
            let offset_y = row_offsets[child.row];
            let size = Vec2::new(column_widths[child.column], row_heights[child.row]);
            let position = Vec2::new(content_origin.x + offset_x, content_origin.y + offset_y);
            child.widget.layout(position, size);
            let bounds = child.widget.bounds();
            max_x = max_x.max(bounds.max.x);
            max_y = max_y.max(bounds.max.y);
        }

        let used_width = if columns == 0 {
            0.0
        } else {
            (max_x - content_origin.x).max(0.0)
        };
        let used_height = if rows == 0 {
            0.0
        } else {
            (max_y - content_origin.y).max(0.0)
        };
        let width = (used_width + self.padding.x * 2.0).clamp(0.0, max_size.x);
        let height = (used_height + self.padding.y * 2.0).clamp(0.0, max_size.y);
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.style.background.is_some()
            || self.style.border_color.is_some()
            || self.style.shadow.is_some()
        {
            draw_container_background(renderer, self.bounds, &self.style);
        }
        for child in &self.children {
            child.widget.render(renderer);
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.widget.is_dirty())
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.widget.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub struct UniformGridChild {
    widget: WidgetRef,
    row: usize,
    column: usize,
}

pub struct UniformGridChildren<'a> {
    iter: Iter<'a, UniformGridChild>,
}

impl<'a> Iterator for UniformGridChildren<'a> {
    type Item = &'a WidgetRef;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|child| &child.widget)
    }
}

impl<'a> DoubleEndedIterator for UniformGridChildren<'a> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|child| &child.widget)
    }
}

pub struct UniformGridChildrenMut<'a> {
    iter: IterMut<'a, UniformGridChild>,
}

impl<'a> Iterator for UniformGridChildrenMut<'a> {
    type Item = &'a mut WidgetRef;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|child| &mut child.widget)
    }
}

impl<'a> DoubleEndedIterator for UniformGridChildrenMut<'a> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|child| &mut child.widget)
    }
}

pub struct UniformGridPanel {
    id: WidgetId,
    children: Vec<UniformGridChild>,
    style: ContainerStyle,
    padding: Vec2,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
}

impl UniformGridPanel {
    pub fn new(style: ContainerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: Vec2::splat(12.0),
            spacing: Vec2::new(12.0, 12.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn add_child<W: Widget + 'static>(
        &mut self,
        widget: W,
        row: usize,
        column: usize,
    ) -> WidgetId {
        let id = widget.id();
        self.children.push(UniformGridChild {
            widget: Box::new(widget),
            row,
            column,
        });
        self.dirty = true;
        id
    }

    pub fn add_child_box(&mut self, widget: WidgetRef, row: usize, column: usize) -> WidgetId {
        let id = widget.id();
        self.children.push(UniformGridChild {
            widget,
            row,
            column,
        });
        self.dirty = true;
        id
    }

    pub fn children(&self) -> UniformGridChildren<'_> {
        UniformGridChildren {
            iter: self.children.iter(),
        }
    }

    pub fn children_mut(&mut self) -> UniformGridChildrenMut<'_> {
        UniformGridChildrenMut {
            iter: self.children.iter_mut(),
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.widget.id() == id)
            .map(|child| child.widget.as_mut())
    }

    pub fn style(&self) -> &ContainerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ContainerStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn set_spacing(&mut self, spacing: Vec2) {
        if (self.spacing.x - spacing.x).abs() > f32::EPSILON
            || (self.spacing.y - spacing.y).abs() > f32::EPSILON
        {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    fn row_column_count(&self) -> (usize, usize) {
        let mut max_row = 0usize;
        let mut max_col = 0usize;
        for child in &self.children {
            max_row = max_row.max(child.row);
            max_col = max_col.max(child.column);
        }
        if self.children.is_empty() {
            (0, 0)
        } else {
            (max_row + 1, max_col + 1)
        }
    }
}

impl Default for UniformGridPanel {
    fn default() -> Self {
        Self::new(ContainerStyle::default())
    }
}

impl Widget for UniformGridPanel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let (rows, columns) = self.row_column_count();
        if rows == 0 || columns == 0 {
            return Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0);
        }

        let mut cell = Vec2::ZERO;
        for child in &self.children {
            let pref = child.widget.preferred_size();
            cell.x = cell.x.max(pref.x);
            cell.y = cell.y.max(pref.y);
        }

        let width = cell.x * columns as f32
            + self.spacing.x * (columns.saturating_sub(1) as f32)
            + self.padding.x * 2.0;
        let height = cell.y * rows as f32
            + self.spacing.y * (rows.saturating_sub(1) as f32)
            + self.padding.y * 2.0;
        Vec2::new(width, height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let (rows, columns) = self.row_column_count();
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let content_size = Vec2::new(
            (max_size.x - self.padding.x * 2.0).max(0.0),
            (max_size.y - self.padding.y * 2.0).max(0.0),
        );

        let mut cell = Vec2::ZERO;
        for child in &self.children {
            let pref = child.widget.preferred_size();
            cell.x = cell.x.max(pref.x);
            cell.y = cell.y.max(pref.y);
        }

        if columns > 0 {
            let pref_width = cell.x * columns as f32 + self.spacing.x * (columns - 1) as f32;
            if pref_width > 0.0 {
                let scale = if pref_width > content_size.x {
                    content_size.x / pref_width
                } else {
                    1.0
                };
                cell.x *= scale;
            }
        }
        if rows > 0 {
            let pref_height = cell.y * rows as f32 + self.spacing.y * (rows - 1) as f32;
            if pref_height > 0.0 {
                let scale = if pref_height > content_size.y {
                    content_size.y / pref_height
                } else {
                    1.0
                };
                cell.y *= scale;
            }
        }

        let mut max_x = content_origin.x;
        let mut max_y = content_origin.y;

        for child in &mut self.children {
            if columns == 0 || rows == 0 {
                continue;
            }
            let offset_x = child.column as f32 * (cell.x + self.spacing.x);
            let offset_y = child.row as f32 * (cell.y + self.spacing.y);
            let position = Vec2::new(content_origin.x + offset_x, content_origin.y + offset_y);
            child.widget.layout(position, cell);
            let bounds = child.widget.bounds();
            max_x = max_x.max(bounds.max.x);
            max_y = max_y.max(bounds.max.y);
        }

        let used_width = if columns == 0 {
            0.0
        } else {
            (max_x - content_origin.x).max(0.0)
        };
        let used_height = if rows == 0 {
            0.0
        } else {
            (max_y - content_origin.y).max(0.0)
        };
        let width = (used_width + self.padding.x * 2.0).clamp(0.0, max_size.x);
        let height = (used_height + self.padding.y * 2.0).clamp(0.0, max_size.y);
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.style.background.is_some()
            || self.style.border_color.is_some()
            || self.style.shadow.is_some()
        {
            draw_container_background(renderer, self.bounds, &self.style);
        }
        for child in &self.children {
            child.widget.render(renderer);
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.widget.is_dirty())
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.widget.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub struct SizeBox {
    id: WidgetId,
    child: Option<WidgetRef>,
    style: ContainerStyle,
    padding: Vec2,
    width: Option<f32>,
    height: Option<f32>,
    min_width: Option<f32>,
    min_height: Option<f32>,
    max_width: Option<f32>,
    max_height: Option<f32>,
    bounds: Rect,
    dirty: bool,
}

impl SizeBox {
    pub fn new(style: ContainerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            child: None,
            style,
            padding: Vec2::splat(8.0),
            width: None,
            height: None,
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn with_child<W: Widget + 'static>(mut self, widget: W) -> Self {
        self.set_child(Box::new(widget));
        self
    }

    pub fn set_child(&mut self, widget: WidgetRef) {
        self.child = Some(widget);
        self.dirty = true;
    }

    pub fn clear_child(&mut self) {
        self.child = None;
        self.dirty = true;
    }

    pub fn child(&self) -> Option<&WidgetRef> {
        self.child.as_ref()
    }

    pub fn child_mut(&mut self) -> Option<&mut WidgetRef> {
        self.child.as_mut()
    }

    pub fn style(&self) -> &ContainerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ContainerStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn set_width(&mut self, width: Option<f32>) {
        if self.width != width {
            self.width = width;
            self.dirty = true;
        }
    }

    pub fn set_height(&mut self, height: Option<f32>) {
        if self.height != height {
            self.height = height;
            self.dirty = true;
        }
    }

    pub fn set_min_width(&mut self, min_width: Option<f32>) {
        if self.min_width != min_width {
            self.min_width = min_width;
            self.dirty = true;
        }
    }

    pub fn set_min_height(&mut self, min_height: Option<f32>) {
        if self.min_height != min_height {
            self.min_height = min_height;
            self.dirty = true;
        }
    }

    pub fn set_max_width(&mut self, max_width: Option<f32>) {
        if self.max_width != max_width {
            self.max_width = max_width;
            self.dirty = true;
        }
    }

    pub fn set_max_height(&mut self, max_height: Option<f32>) {
        if self.max_height != max_height {
            self.max_height = max_height;
            self.dirty = true;
        }
    }

    fn resolve_dimension(
        preferred: f32,
        specified: Option<f32>,
        min: Option<f32>,
        max: Option<f32>,
        available: f32,
    ) -> f32 {
        let mut size = specified.unwrap_or(preferred);
        if let Some(min) = min {
            size = size.max(min);
        }
        if let Some(max) = max {
            size = size.min(max);
        }
        size.min(available.max(0.0))
    }
}

impl Default for SizeBox {
    fn default() -> Self {
        Self::new(ContainerStyle::default())
    }
}

impl Widget for SizeBox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let child_pref = self
            .child
            .as_ref()
            .map(|child| child.preferred_size())
            .unwrap_or(Vec2::ZERO);
        let width = Self::resolve_dimension(
            child_pref.x,
            self.width,
            self.min_width,
            self.max_width,
            f32::INFINITY,
        );
        let height = Self::resolve_dimension(
            child_pref.y,
            self.height,
            self.min_height,
            self.max_height,
            f32::INFINITY,
        );
        Vec2::new(width + self.padding.x * 2.0, height + self.padding.y * 2.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let available = Vec2::new(
            (max_size.x - self.padding.x * 2.0).max(0.0),
            (max_size.y - self.padding.y * 2.0).max(0.0),
        );
        let child_pref = self
            .child
            .as_ref()
            .map(|child| child.preferred_size())
            .unwrap_or(Vec2::ZERO);
        let width = Self::resolve_dimension(
            child_pref.x,
            self.width,
            self.min_width,
            self.max_width,
            available.x,
        );
        let height = Self::resolve_dimension(
            child_pref.y,
            self.height,
            self.min_height,
            self.max_height,
            available.y,
        );
        let size = Vec2::new(width + self.padding.x * 2.0, height + self.padding.y * 2.0);
        let final_width = size.x.min(max_size.x);
        let final_height = size.y.min(max_size.y);
        self.bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + final_width, origin.y + final_height),
        );
        if let Some(child) = &mut self.child {
            child.layout(content_origin, Vec2::new(width, height));
        }
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.style.background.is_some()
            || self.style.border_color.is_some()
            || self.style.shadow.is_some()
        {
            draw_container_background(renderer, self.bounds, &self.style);
        }
        if let Some(child) = &self.child {
            child.render(renderer);
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.child
            .as_ref()
            .map(|child| child.is_dirty())
            .unwrap_or(false)
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        if let Some(child) = &mut self.child {
            child.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
