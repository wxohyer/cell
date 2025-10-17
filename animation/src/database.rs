use std::collections::HashMap;
use std::sync::Arc;

use crate::core::AnimationCurve;

/// In-memory storage for reusable animation assets such as easing curves.
#[derive(Default)]
pub struct AnimationDatabase {
    curves: HashMap<String, Arc<dyn AnimationCurve>>,
}

impl AnimationDatabase {
    pub fn new() -> Self {
        Self {
            curves: HashMap::new(),
        }
    }

    pub fn register_curve<S: Into<String>>(
        &mut self,
        name: S,
        curve: Arc<dyn AnimationCurve>,
    ) -> Option<Arc<dyn AnimationCurve>> {
        self.curves.insert(name.into(), curve)
    }

    pub fn curve(&self, name: &str) -> Option<Arc<dyn AnimationCurve>> {
        self.curves.get(name).cloned()
    }

    pub fn curve_names(&self) -> impl Iterator<Item = &String> {
        self.curves.keys()
    }
}
