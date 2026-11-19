fn main() {
    cell_editor::run().expect("failed to run Cell Editor");
    #[cfg(not(target_arch = "wasm32"))]
    cell_project::finish_idle_project_object_collection();
}
