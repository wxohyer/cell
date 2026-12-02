//! Defer baking an already visible container while its paint changes on consecutive frames.

use eui::ExternalImageId;
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct SurfaceSettling {
    generations: HashMap<ExternalImageId, u64>,
}

impl SurfaceSettling {
    /// First paint can warm immediately. A replacement waits for one observation
    /// of stable paint, since the changing frame already contains direct paint.
    pub(crate) fn changing(&mut self, image: ExternalImageId, generation: u64) -> bool {
        self.generations
            .insert(image, generation)
            .is_some_and(|old| old != generation)
    }

    pub(crate) fn retain(&mut self, visible: impl Fn(ExternalImageId) -> bool) {
        self.generations.retain(|id, _| visible(*id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_resize_does_not_bake_each_intermediate_size() {
        let mut surfaces = SurfaceSettling::default();
        let left = ExternalImageId::new();
        let right = ExternalImageId::new();
        assert!(!surfaces.changing(left, 1));
        assert!(!surfaces.changing(right, 1));
        for generation in 2..120 {
            assert!(surfaces.changing(left, generation));
            assert!(!surfaces.changing(right, 1));
        }
        assert!(!surfaces.changing(left, 119));
        surfaces.retain(|owner| owner == right);
        assert!(!surfaces.changing(left, 120));
    }
}
