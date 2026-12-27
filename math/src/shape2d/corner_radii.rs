use crate::core::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
/// 描述矩形四个角圆角大小的集合。
pub struct CornerRadii {
    /// 左上角的圆角半径。
    pub top_left: f32,
    /// 右上角的圆角半径。
    pub top_right: f32,
    /// 右下角的圆角半径。
    pub bottom_right: f32,
    /// 左下角的圆角半径。
    pub bottom_left: f32,
}

impl CornerRadii {
    pub const ZERO: Self = Self::same(0.0);

    pub const fn new(top_left: f32, top_right: f32, bottom_right: f32, bottom_left: f32) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }

    pub const fn same(radius: f32) -> Self {
        Self::new(radius, radius, radius, radius)
    }

    /// 构造四角相同的圆角集合（`same` 的语义别名）。
    pub const fn uniform(radius: f32) -> Self {
        Self::same(radius)
    }

    /// 计算嵌套子容器的同心圆角：`R_inner = max(R_outer - padding, 0)`。
    pub fn concentric_inner(self, padding: f32) -> Self {
        let inset = padding.max(0.0);
        Self {
            top_left: (self.top_left - inset).max(0.0),
            top_right: (self.top_right - inset).max(0.0),
            bottom_right: (self.bottom_right - inset).max(0.0),
            bottom_left: (self.bottom_left - inset).max(0.0),
        }
    }

    pub fn with_top_left(mut self, radius: f32) -> Self {
        self.top_left = radius;
        self
    }

    pub fn with_top_right(mut self, radius: f32) -> Self {
        self.top_right = radius;
        self
    }

    pub fn with_bottom_right(mut self, radius: f32) -> Self {
        self.bottom_right = radius;
        self
    }

    pub fn with_bottom_left(mut self, radius: f32) -> Self {
        self.bottom_left = radius;
        self
    }

    pub fn is_zero(&self) -> bool {
        self.top_left <= f32::EPSILON
            && self.top_right <= f32::EPSILON
            && self.bottom_right <= f32::EPSILON
            && self.bottom_left <= f32::EPSILON
    }

    pub fn map(self, mut f: impl FnMut(f32) -> f32) -> Self {
        Self {
            top_left: f(self.top_left),
            top_right: f(self.top_right),
            bottom_right: f(self.bottom_right),
            bottom_left: f(self.bottom_left),
        }
    }

    pub fn min(self, other: Self) -> Self {
        Self {
            top_left: self.top_left.min(other.top_left),
            top_right: self.top_right.min(other.top_right),
            bottom_right: self.bottom_right.min(other.bottom_right),
            bottom_left: self.bottom_left.min(other.bottom_left),
        }
    }

    pub fn max(self, other: Self) -> Self {
        Self {
            top_left: self.top_left.max(other.top_left),
            top_right: self.top_right.max(other.top_right),
            bottom_right: self.bottom_right.max(other.bottom_right),
            bottom_left: self.bottom_left.max(other.bottom_left),
        }
    }

    pub fn shrink(self, amount: f32) -> Self {
        if amount <= 0.0 {
            return self;
        }
        self.map(|radius| (radius - amount).max(0.0))
    }

    pub fn normalized(self, size: Vec2) -> Self {
        let mut radii = self.map(|radius| radius.max(0.0));
        let width = size.x.max(0.0);
        let height = size.y.max(0.0);
        if width <= f32::EPSILON || height <= f32::EPSILON {
            return Self::ZERO;
        }

        let mut scale: f32 = 1.0;
        let limits = [
            (radii.top_left + radii.top_right, width),
            (radii.bottom_left + radii.bottom_right, width),
            (radii.top_left + radii.bottom_left, height),
            (radii.top_right + radii.bottom_right, height),
        ];

        for (sum, limit) in limits {
            if sum > limit && sum > 0.0 {
                scale = scale.min(limit / sum);
            }
        }

        if scale < 1.0 {
            radii = radii.map(|radius| radius * scale);
        }

        radii
    }
}

impl Default for CornerRadii {
    fn default() -> Self {
        Self::ZERO
    }
}

impl From<f32> for CornerRadii {
    fn from(radius: f32) -> Self {
        Self::same(radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_radii_normalization_limits_pairs() {
        let radii = CornerRadii::new(30.0, 30.0, 30.0, 30.0);
        let normalized = radii.normalized(Vec2::new(40.0, 20.0));
        assert!(normalized.top_left >= 0.0 && normalized.top_left <= radii.top_left);
        assert!(normalized.top_right >= 0.0 && normalized.top_right <= radii.top_right);
        assert!(normalized.bottom_left >= 0.0 && normalized.bottom_left <= radii.bottom_left);
        assert!(normalized.bottom_right >= 0.0 && normalized.bottom_right <= radii.bottom_right);
        assert!(normalized.top_left + normalized.top_right <= 40.0 + 1.0e-4);
        assert!(normalized.bottom_left + normalized.bottom_right <= 40.0 + 1.0e-4);
        assert!(normalized.top_left + normalized.bottom_left <= 20.0 + 1.0e-4);
        assert!(normalized.top_right + normalized.bottom_right <= 20.0 + 1.0e-4);
        assert!(normalized.top_left > 0.0);
    }
}
