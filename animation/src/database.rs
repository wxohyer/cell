use std::collections::{HashMap, hash_map::Entry};
use std::sync::Arc;

use crate::core::{AnimationCurve, Easing};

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

    pub fn with_builtin_curves() -> Self {
        let mut db = Self::new();
        db.register_builtin_curves();
        db
    }

    pub fn register_curve<S: Into<String>>(
        &mut self,
        name: S,
        curve: Arc<dyn AnimationCurve>,
    ) -> Option<Arc<dyn AnimationCurve>> {
        self.curves.insert(name.into(), curve)
    }

    pub fn register_curve_if_absent<S, F>(&mut self, name: S, factory: F) -> bool
    where
        S: Into<String>,
        F: FnOnce() -> Arc<dyn AnimationCurve>,
    {
        let name = name.into();
        match self.curves.entry(name) {
            Entry::Occupied(_) => false,
            Entry::Vacant(entry) => {
                entry.insert(factory());
                true
            }
        }
    }

    pub fn register_easing<S: Into<String>>(
        &mut self,
        name: S,
        easing: Easing,
    ) -> Option<Arc<dyn AnimationCurve>> {
        self.register_curve(name, easing.curve())
    }

    pub fn register_builtin_curves(&mut self) {
        for (name, easing) in BUILTIN_CURVES {
            let easing = *easing;
            self.register_curve_if_absent(*name, || easing.curve());
        }
    }

    pub fn curve(&self, name: &str) -> Option<Arc<dyn AnimationCurve>> {
        self.curves.get(name).cloned()
    }

    pub fn curve_names(&self) -> impl Iterator<Item = &String> {
        self.curves.keys()
    }
}

const BUILTIN_CURVES: &[(&str, Easing)] = &[
    ("linear", Easing::Linear),
    ("ease", Easing::Ease),
    ("ease_in", Easing::EaseIn),
    ("ease_out", Easing::EaseOut),
    ("ease_in_out", Easing::EaseInOut),
    ("ease-in", Easing::EaseIn),
    ("ease-out", Easing::EaseOut),
    ("ease-in-out", Easing::EaseInOut),
    ("ease_in_quad", Easing::QuadIn),
    ("ease_out_quad", Easing::QuadOut),
    ("ease_in_out_quad", Easing::QuadInOut),
    ("ease_in_cubic", Easing::CubicIn),
    ("ease_out_cubic", Easing::CubicOut),
    ("ease_in_out_cubic", Easing::CubicInOut),
    ("ease_in_quart", Easing::QuartIn),
    ("ease_out_quart", Easing::QuartOut),
    ("ease_in_out_quart", Easing::QuartInOut),
    ("ease_in_quint", Easing::QuintIn),
    ("ease_out_quint", Easing::QuintOut),
    ("ease_in_out_quint", Easing::QuintInOut),
    ("ease_in_sine", Easing::SineIn),
    ("ease_out_sine", Easing::SineOut),
    ("ease_in_out_sine", Easing::SineInOut),
    ("ease_in_expo", Easing::ExpoIn),
    ("ease_out_expo", Easing::ExpoOut),
    ("ease_in_out_expo", Easing::ExpoInOut),
    ("ease_in_circ", Easing::CircIn),
    ("ease_out_circ", Easing::CircOut),
    ("ease_in_out_circ", Easing::CircInOut),
    ("ease_in_back", Easing::BackIn),
    ("ease_out_back", Easing::BackOut),
    ("ease_in_out_back", Easing::BackInOut),
    ("ease_in_elastic", Easing::ElasticIn),
    ("ease_out_elastic", Easing::ElasticOut),
    ("ease_in_out_elastic", Easing::ElasticInOut),
    ("ease_in_bounce", Easing::BounceIn),
    ("ease_out_bounce", Easing::BounceOut),
    ("ease_in_out_bounce", Easing::BounceInOut),
];
