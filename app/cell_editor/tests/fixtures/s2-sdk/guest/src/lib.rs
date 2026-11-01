use cell_blueprint_function::{blueprint_function, blueprint_library};

#[blueprint_function(
    id = "concat",
    version = "1.0.0",
    name = "S2 SDK concat",
    pure,
    call = "task",
    deterministic,
    inputs(
        left(id = "left", max_bytes = 4096),
        right(id = "right", max_bytes = 4096)
    ),
    outputs(result(id = "result", max_bytes = 8192))
)]
pub fn concat(mut left: String, right: String) -> String {
    left.push_str(&right);
    left
}

blueprint_library! {
    id: "org.qa.s2.concat.qa20261102",
    namespace: "6b8320b5-bbfe-4736-bf63-e191db423dc5",
    version: "1.0.0", name: "S2 real SDK String input QA",
    description: "One actual SDK callable for bounded String input and nonhot Reference delivery.",
    guest: true, functions: [concat],
}
