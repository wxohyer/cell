use cell_blueprint_function::{blueprint_function, blueprint_library};
#[blueprint_function(
 id = "affine_mix", version = "1.0.0", name = "SDK QA affine mix",
 pure, call = "task", deterministic,
 inputs(left(id = "left"), right(id = "right"), weight(id = "weight", min = 0.0, max = 1.0)),
 parameters(gain(id = "gain", default = 1.0, min = -8.0, max = 8.0)),
 outputs(result(id = "result"))
)]
pub fn affine_mix(left: f64, right: f64, weight: f64, gain: f64) -> f64 {
    (left + (right - left) * weight) * gain
}
blueprint_library! {
 id: "org.qa.generic.affine.qa20261101",
 namespace: "a71fd8d2-5b41-4cc1-93f8-1a635f68f0ae",
 version: "1.0.0", name: "Generic SDK external QA",
 description: "Unregistered external Number function with an editable gain parameter.",
 guest: true, functions: [affine_mix],
}
#[cfg(test)]
mod tests {
    #[test]
    fn direct_values_and_editable_parameter() {
        assert_eq!(super::affine_mix(2.0, 10.0, 0.25, 1.0), 4.0);
        assert_eq!(super::affine_mix(2.0, 10.0, 0.25, 2.0), 8.0);
    }
}
