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
    fn pick_hdr_recovery_readonly(&mut self) -> ProjectSelectionResult {
        self.pick(ProjectSelectionPurpose::Open)
    }
}

#[derive(Default)]
pub struct PlatformProjectPicker;

impl ProjectPicker for PlatformProjectPicker {
    fn pick_hdr_recovery_readonly(&mut self) -> ProjectSelectionResult {
        rfd::FileDialog::new()
            .set_title("只读恢复查看 HDR 原项目 · 新会话不保留原撤销历史")
            .pick_folder()
            .map_or(ProjectSelectionResult::Cancelled, |path| {
                ProjectSelectionResult::Selected(ProjectSelection::NativePath(
                    path.to_string_lossy().into_owned(),
                ))
            })
    }
    fn pick(&mut self, purpose: ProjectSelectionPurpose) -> ProjectSelectionResult {
        let selected = match purpose {
            ProjectSelectionPurpose::Create => rfd::FileDialog::new()
                .set_title("创建 Cell 项目")
                .add_filter("Cell Project", &["cell"])
                .set_file_name("Untitled.cell")
                .save_file()
                .map(ensure_cell_extension),
            ProjectSelectionPurpose::UpgradeFormat => rfd::FileDialog::new()
                .set_title("升级项目作者格式 · 请选择已关闭的项目目录")
                .pick_folder(),
            ProjectSelectionPurpose::RecoverFormat => rfd::FileDialog::new()
                .set_title("恢复项目格式升级 · 请选择已关闭的原项目目录")
                .pick_folder(),
            ProjectSelectionPurpose::Open => rfd::FileDialog::new()
                .set_title("打开 Cell 项目目录")
                .pick_folder(),
        };
        selected.map_or(ProjectSelectionResult::Cancelled, |path| {
            ProjectSelectionResult::Selected(ProjectSelection::NativePath(
                path.to_string_lossy().into_owned(),
            ))
        })
    }
}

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

#[cfg(test)]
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
