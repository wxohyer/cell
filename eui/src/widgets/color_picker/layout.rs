use super::*;

pub(super) struct ColorValueLayout {
    pub(super) format: Rect,
    pub(super) fields: Vec<(usize, Rect)>,
    pub(super) alpha_label: Option<Rect>,
    pub(super) height: f32,
}

impl ColorPicker {
    /// Allocate complete display strings, including units and spinner chrome.
    /// Color changes do not change these maximum-string budgets.
    pub(super) fn value_layout(&self, width: f32) -> ColorValueLayout {
        let width = width.max(0.);
        let height = self.style.value_row_height;
        let gap = 4.;
        let row_gap = 8.;
        let count = self.field_count();
        let format_width = if self.disabled_format {
            0.
        } else {
            self.style.format_width.min(width)
        };
        let alpha_width = if self.show_alpha {
            self.fields[3].readable_width("100%", 52.).min(width)
        } else {
            0.
        };
        let minimums: Vec<f32> = (0..count)
            .map(|index| {
                let (sample, minimum) = match (self.format, index) {
                    (ColorFormat::Hex, _) => ("FFFFFF", 64.),
                    (ColorFormat::Hsb, 0) => ("360", 40.),
                    (ColorFormat::Hsb, _) => ("100%", 52.),
                    _ => ("255", 40.),
                };
                self.field(index).readable_width(sample, minimum)
            })
            .collect();
        let rect = |x: f32, y: f32, w: f32| {
            Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + w.max(0.), y + height))
        };
        let mut result = ColorValueLayout {
            format: rect(0., 0., format_width),
            fields: Vec::with_capacity(4),
            alpha_label: None,
            height,
        };
        let color_minimum = minimums.iter().sum::<f32>() + (count - 1) as f32 * gap;
        let leading = if format_width > 0. {
            format_width + gap
        } else {
            0.
        };
        let trailing = if self.show_alpha {
            alpha_width + gap
        } else {
            0.
        };
        if leading + color_minimum + trailing <= width {
            let extra = (width - leading - trailing - color_minimum) / count as f32;
            let mut x = leading;
            for (index, minimum) in minimums.iter().enumerate() {
                let field_width = minimum + extra;
                result.fields.push((index, rect(x, 0., field_width)));
                x += field_width + gap;
            }
            if self.show_alpha {
                result
                    .fields
                    .push((3, rect(width - alpha_width, 0., alpha_width)));
            }
            return result;
        }

        // Keep the format/alpha controls together, then give the channels their
        // own row. Narrow hosts wrap channels instead of scaling their glyphs.
        let mut y = 0.;
        if format_width > 0. || self.show_alpha {
            if self.show_alpha {
                let alpha_y = if format_width > 0. && format_width + gap + alpha_width > width {
                    height + row_gap
                } else {
                    0.
                };
                let alpha_x = width - alpha_width;
                result.fields.push((3, rect(alpha_x, alpha_y, alpha_width)));
                let label_width = estimate_text_size("透明度", 12.).x;
                if alpha_y == 0. && alpha_x - gap - label_width >= leading {
                    result.alpha_label = Some(rect(alpha_x - gap - label_width, 0., label_width));
                }
                y = alpha_y;
            }
            y += height + row_gap;
        }
        let mut start = 0;
        while start < count {
            let mut end = start + 1;
            let mut used = minimums[start].min(width);
            while end < count && used + gap + minimums[end] <= width {
                used += gap + minimums[end];
                end += 1;
            }
            let extra = (width - used).max(0.) / (end - start) as f32;
            let mut x = 0.;
            for (index, minimum) in minimums.iter().enumerate().take(end).skip(start) {
                let field_width = minimum.min(width) + extra;
                result.fields.push((index, rect(x, y, field_width)));
                x += field_width + gap;
            }
            start = end;
            if start < count {
                y += height + row_gap;
            }
        }
        result.height = y + height;
        result
    }
}
