use crate::command::ProjectPathPurpose;

#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectPathSelection {
    Selected(String),
    Cancelled,
    Unsupported(String),
}

pub trait ProjectPathPicker {
    fn pick(&mut self, purpose: ProjectPathPurpose) -> ProjectPathSelection;
}

#[derive(Default)]
pub struct PlatformProjectPathPicker;

impl ProjectPathPicker for PlatformProjectPathPicker {
    fn pick(&mut self, purpose: ProjectPathPurpose) -> ProjectPathSelection {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let selected = match purpose {
                ProjectPathPurpose::Create => rfd::FileDialog::new()
                    .set_title("创建 Cell 项目")
                    .add_filter("Cell Project", &["cell"])
                    .set_file_name("Untitled.cell")
                    .save_file()
                    .map(ensure_cell_extension),
                ProjectPathPurpose::Open => rfd::FileDialog::new()
                    .set_title("打开 Cell 项目目录")
                    .pick_folder(),
            };
            return selected.map_or(ProjectPathSelection::Cancelled, |path| {
                ProjectPathSelection::Selected(path.to_string_lossy().into_owned())
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = purpose;
            ProjectPathSelection::Unsupported(
                "Web 项目使用 IndexedDB 逻辑身份，不能选择本地目录".into(),
            )
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn ensure_cell_extension(mut path: std::path::PathBuf) -> std::path::PathBuf {
    if path.extension().and_then(|value| value.to_str()) != Some("cell") {
        path.set_extension("cell");
    }
    path
}

#[cfg(test)]
pub struct FixedProjectPathPicker {
    selections: std::collections::VecDeque<ProjectPathSelection>,
}

#[cfg(test)]
impl FixedProjectPathPicker {
    pub fn new(selections: impl IntoIterator<Item = ProjectPathSelection>) -> Self {
        Self {
            selections: selections.into_iter().collect(),
        }
    }
}

#[cfg(test)]
impl ProjectPathPicker for FixedProjectPathPicker {
    fn pick(&mut self, _purpose: ProjectPathPurpose) -> ProjectPathSelection {
        self.selections
            .pop_front()
            .unwrap_or(ProjectPathSelection::Cancelled)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn create_selection_normalizes_cell_extension() {
        let path = ensure_cell_extension(std::path::PathBuf::from("Demo"));
        assert_eq!(path, std::path::PathBuf::from("Demo.cell"));
        let unchanged = ensure_cell_extension(std::path::PathBuf::from("Demo.cell"));
        assert_eq!(unchanged, std::path::PathBuf::from("Demo.cell"));
    }
}
