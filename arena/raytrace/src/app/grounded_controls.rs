//! Temporary camera-visible environment projection, independent of illumination.
use super::*;
use cell_3d::render_recipe::GroundedBackground;
impl RaytraceApp {
    pub(super) fn fit_grounded_parameters(&self) -> GroundedBackground {
        let Some(scene) = &self.prepared else {
            return GroundedBackground::default();
        };
        let [low, high] = scene.bounds();
        let size = (0..3).map(|i| high[i] - low[i]).fold(1e-4f32, f32::max);
        GroundedBackground {
            capture_height: size * 2.,
            radius: size * 20.,
            ground_height: low[1],
            center: [
                low[0] + (high[0] - low[0]) * 0.5,
                low[2] + (high[2] - low[2]) * 0.5,
            ],
        }
    }
    pub(super) fn sync_grounded_controls(&mut self) {
        self.check_control(
            "grounded-enabled",
            self.settings.grounded_background.is_some(),
            true,
        );
        let d = self.grounded_parameters;
        for (name, value) in [
            ("grounded-height", d.capture_height),
            ("grounded-radius", d.radius),
            ("grounded-ground", d.ground_height),
            ("grounded-x", d.center[0]),
            ("grounded-z", d.center[1]),
        ] {
            self.number_control(name, value as f64, true);
        }
    }
    pub(super) fn change_grounded_bool(&mut self, name: &str, enabled: bool) -> bool {
        if name != "grounded-enabled" {
            return false;
        }
        self.settings.grounded_background = enabled.then_some(self.grounded_parameters);
        self.sync_grounded_controls();
        self.reset_job();
        true
    }
    pub(super) fn change_grounded_number(&mut self, name: &str, value: f64) -> bool {
        let mut next = self.grounded_parameters;
        match name {
            "grounded-height" => next.capture_height = value as f32,
            "grounded-radius" => next.radius = value as f32,
            "grounded-ground" => next.ground_height = value as f32,
            "grounded-x" => next.center[0] = value as f32,
            "grounded-z" => next.center[1] = value as f32,
            _ => return false,
        }
        if let Err(error) = next.validate() {
            self.status(error);
            self.sync_grounded_controls();
            return true;
        }
        self.grounded_parameters = next;
        if self.settings.grounded_background.is_some() {
            self.settings.grounded_background = Some(next);
            self.reset_job();
        }
        self.sync_grounded_controls();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grounded_semantic_controls_preserve_camera_lighting_and_valid_draft() {
        let mut app = RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            false,
        );
        let camera = app.camera;
        let original = app.settings;
        let action = |app: &RaytraceApp, name: &str, value: UiActionValue| {
            UiAction::new(
                app.ui.output().id(name).unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(value)
        };
        app.adjust(&action(&app, "grounded-enabled", UiActionValue::Bool(true)));
        assert!(app.settings.grounded_background.is_some());
        app.adjust(&action(&app, "grounded-height", UiActionValue::Number(3.)));
        assert_eq!(app.settings.grounded_background.unwrap().capture_height, 3.);
        let accepted = app.grounded_parameters;
        app.adjust(&action(&app, "grounded-radius", UiActionValue::Number(1.)));
        assert_eq!(
            app.grounded_parameters, accepted,
            "rejected draft preserves valid dome"
        );
        app.adjust(&action(
            &app,
            "grounded-enabled",
            UiActionValue::Bool(false),
        ));
        assert_eq!(app.settings, original);
        assert_eq!(app.camera, camera);
        app.adjust(&action(&app, "grounded-enabled", UiActionValue::Bool(true)));
        assert_eq!(app.settings.grounded_background, Some(accepted));
    }
}
