# Effect render shared

CPU-only binding of already authorized Effect, Model and Texture descriptors into
`EffectRenderResources`, plus bounded program bounds sampling. Scene playback and
Effect asset preview share this one implementation. Callers retain ProjectSession
authorization and provide exact resource versions and byte access; this crate has
no project session, Widget, GPU device or submit. Validate with
`cargo test --locked -p effect_render_shared` and the Scene/Effect integration tests.
