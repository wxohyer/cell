use crate::command::{ProjectSelection, ProjectSelectionPurpose};

#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectSelectionResult {
    Selected(ProjectSelection),
    Cancelled,
    Unsupported(String),
}

pub trait ProjectPicker {
    fn pick(&mut self, purpose: ProjectSelectionPurpose) -> ProjectSelectionResult;
}

#[derive(Default)]
pub struct PlatformProjectPicker;

impl ProjectPicker for PlatformProjectPicker {
    fn pick(&mut self, purpose: ProjectSelectionPurpose) -> ProjectSelectionResult {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let selected = match purpose {
                ProjectSelectionPurpose::Create => rfd::FileDialog::new()
                    .set_title("创建 Cell 项目")
                    .add_filter("Cell Project", &["cell"])
                    .set_file_name("Untitled.cell")
                    .save_file()
                    .map(ensure_cell_extension),
                ProjectSelectionPurpose::Open => rfd::FileDialog::new()
                    .set_title("打开 Cell 项目目录")
                    .pick_folder(),
            };
            return selected.map_or(ProjectSelectionResult::Cancelled, |path| {
                ProjectSelectionResult::Selected(ProjectSelection::NativePath(
                    path.to_string_lossy().into_owned(),
                ))
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = purpose;
            ProjectSelectionResult::Unsupported(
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
pub struct FixedProjectPicker {
    selections: std::collections::VecDeque<ProjectSelectionResult>,
}

#[cfg(test)]
impl FixedProjectPicker {
    pub fn new(selections: impl IntoIterator<Item = ProjectSelectionResult>) -> Self {
        Self {
            selections: selections.into_iter().collect(),
        }
    }
}

#[cfg(test)]
impl ProjectPicker for FixedProjectPicker {
    fn pick(&mut self, _purpose: ProjectSelectionPurpose) -> ProjectSelectionResult {
        self.selections
            .pop_front()
            .unwrap_or(ProjectSelectionResult::Cancelled)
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
