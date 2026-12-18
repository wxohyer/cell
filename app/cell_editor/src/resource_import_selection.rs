//! A single file chooser. Select the importer before reading any file content.
use super::*;
use crate::gltf_source::GltfSource;
use crate::image_file_picker::{AUDIO, GAUSSIAN, IMAGES, SourcePolicy, single_resource_source};
use cell_project::{ProjectEntryRef, ProjectImportFile, ProjectRevision};

#[derive(Clone, Debug)]
pub(crate) struct ImportTarget {
    pub project: db::ProjectId,
    pub destination: ProjectEntryRef,
    pub revision: ProjectRevision,
    pub generation: u64,
    pub document_limits: bool,
}

pub(crate) struct SelectedResources {
    pub target: ImportTarget,
    pub files: ResourceFiles,
}

pub(crate) enum ResourceFiles {
    Package(Vec<u8>),
    Effect(ProjectImportFile),
    Model(GltfSource),
    Audio(Vec<ProjectImportFile>),
    Images(Vec<ProjectImportFile>),
    Gaussian(ProjectImportFile),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Package,
    Effect,
    Model,
    Audio,
    Images,
    Gaussian,
}

const PACKAGE: SourcePolicy = single_resource_source(&["cellpack"], MAX_BYTES);
const EFFECT: SourcePolicy =
    single_resource_source(&["fx"], cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64);
#[cfg(not(target_arch = "wasm32"))]
const MODEL_EXTENSIONS: &[&str] = &["glb", "gltf"];
#[cfg(target_arch = "wasm32")]
const MODEL_EXTENSIONS: &[&str] = &["glb"];
const MODEL: SourcePolicy =
    single_resource_source(MODEL_EXTENSIONS, scene_editor::MAX_SELF_CONTAINED_GLB_BYTES);

impl Format {
    const ALL: [Self; 6] = [
        Self::Package,
        Self::Effect,
        Self::Model,
        Self::Audio,
        Self::Images,
        Self::Gaussian,
    ];

    const fn policy(self) -> SourcePolicy {
        match self {
            Self::Package => PACKAGE,
            Self::Effect => EFFECT,
            Self::Model => MODEL,
            Self::Audio => AUDIO,
            Self::Images => IMAGES,
            Self::Gaussian => GAUSSIAN,
        }
    }

    fn input_policy(self, document: bool) -> SourcePolicy {
        match self {
            Self::Audio | Self::Images | Self::Gaussian => {
                self.policy().for_document_import(document)
            }
            // A model or package is a container for several resources. Limit
            // the individual decoded resource, not the whole source file.
            _ => self.policy(),
        }
    }

    fn classify(names: impl IntoIterator<Item = impl AsRef<str>>) -> Result<Self, String> {
        let mut result = None;
        let mut count = 0;
        for name in names {
            let name = name.as_ref();
            let format = Self::ALL
                .into_iter()
                .find(|format| format.policy().accepts_name(name))
                .ok_or_else(|| format!("不支持导入文件“{name}”"))?;
            if result.is_some_and(|value| value != format) {
                return Err("请将不同类型的资源分批导入，未导入任何文件".into());
            }
            result = Some(format);
            count += 1;
        }
        let format = result.ok_or("未选择资源")?;
        if count > format.policy().max_files {
            return Err(format!(
                "此类资源一次最多选择 {} 个文件",
                format.policy().max_files
            ));
        }
        Ok(format)
    }

    fn from_sources(self, mut files: Vec<ProjectImportFile>) -> ResourceFiles {
        match self {
            Self::Package => ResourceFiles::Package(files.remove(0).bytes),
            Self::Effect => ResourceFiles::Effect(files.remove(0)),
            #[cfg(target_arch = "wasm32")]
            Self::Model => {
                let file = files.remove(0);
                ResourceFiles::Model(GltfSource::self_contained(file.bytes, file.name))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Self::Model => unreachable!("desktop model sources need the selected directory lease"),
            Self::Audio => ResourceFiles::Audio(files),
            Self::Images => ResourceFiles::Images(files),
            Self::Gaussian => ResourceFiles::Gaussian(files.remove(0)),
        }
    }
}

impl ResourcePackagePicker {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn select_import_files_for_test(&self, paths: Vec<std::path::PathBuf>) {
        let mut state = self.0.lock().unwrap();
        assert!(!state.pending && state.test_import_selection.is_none());
        state.test_import_selection = Some(Some(paths));
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn test_import_selection_consumed(&self) -> bool {
        self.0.lock().unwrap().test_import_selection.is_none()
    }

    pub fn pick_resources(&self, target: ImportTarget) -> bool {
        if self.is_pending() {
            return false;
        }
        self.0.lock().unwrap().pending = true;
        let extensions = Format::ALL
            .into_iter()
            .flat_map(|format| format.policy().extensions.iter().copied())
            .collect::<Vec<_>>();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let choose = || {
                rfd::FileDialog::new()
                    .set_title("导入资源")
                    .add_filter("支持的资源", &extensions)
                    .pick_files()
            };
            #[cfg(test)]
            let paths = {
                let chosen = self.0.lock().unwrap().test_import_selection.take();
                chosen.unwrap_or_else(choose)
            };
            #[cfg(not(test))]
            let paths = choose();
            if let Some(paths) = paths.filter(|paths| !paths.is_empty()) {
                self.dispatch_native(move || {
                    Ok(PackageFileResult::Import(
                        read_native_resources(&paths, target.document_limits)
                            .map(|files| Some(SelectedResources { target, files })),
                    ))
                });
            } else {
                self.0.lock().unwrap().result = Some(Ok(PackageFileResult::Import(Ok(None))));
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let accept = extensions
                .iter()
                .map(|ext| format!(".{ext}"))
                .collect::<Vec<_>>()
                .join(",");
            let state = self.0.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = read_web_resources(&accept, target.document_limits)
                    .await
                    .map(|selection| selection.map(|files| SelectedResources { target, files }));
                state.lock().unwrap().result = Some(Ok(PackageFileResult::Import(result)));
            });
        }
        true
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_native_resources(
    paths: &[std::path::PathBuf],
    document: bool,
) -> Result<ResourceFiles, String> {
    let names = paths
        .iter()
        .map(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .ok_or("所选文件名不是有效的 Unicode 文本")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let format = Format::classify(names)?;
    match format {
        Format::Package => read_native(&paths[0]).map(ResourceFiles::Package),
        // Desktop glTF can contain bounded relative companions; preserve its source path.
        Format::Model => GltfSource::read_native(&paths[0]).map(ResourceFiles::Model),
        _ => crate::image_file_picker::read_native_sources(paths, format.input_policy(document))
            .map(|files| format.from_sources(files)),
    }
}

#[cfg(target_arch = "wasm32")]
async fn read_web_resources(accept: &str, document: bool) -> Result<Option<ResourceFiles>, String> {
    let Some(files) = crate::web_resource_file_dialog::select_files(
        "导入资源",
        accept,
        "请选择资源包、特效、GLB、图片、声音或高斯模型。一次选择同类资源；资源包、特效和模型请单选。",
    )
    .await?
    .filter(|files| !files.is_empty())
    else {
        return Ok(None);
    };
    let format = Format::classify(files.iter().map(|file| file.name()))?;
    let files =
        crate::image_file_picker::read_web_sources(files, format.input_policy(document)).await?;
    Ok(Some(format.from_sources(files)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_dispatch_covers_effect_package_and_existing_sources() {
        for (file, expected) in [
            ("effect.FX", Format::Effect),
            ("resources.cellpack", Format::Package),
            ("cube.GLB", Format::Model),
            ("click.ogg", Format::Audio),
            ("picture.svg", Format::Images),
            ("cloud.ply", Format::Gaussian),
        ] {
            assert_eq!(Format::classify([file]).unwrap(), expected);
        }
        assert_eq!(
            Format::classify(["click.wav", "music.MP3"]).unwrap(),
            Format::Audio
        );
        assert_eq!(
            Format::classify(["photo.png", "chart.SVG"]).unwrap(),
            Format::Images
        );
        assert!(Format::classify(["effect.fx", "music.ogg"]).is_err());
        assert!(Format::classify(["effect1.fx", "effect2.fx"]).is_err());
        assert!(Format::classify(["archive.zip"]).is_err());
        assert!(Format::classify(["audio.wav"; 9]).is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_package_and_glb_use_distinct_payloads() {
        let directory = tempfile::tempdir().unwrap();
        let package = directory.path().join("Selected.cellpack");
        let glb = directory.path().join("Cube.GLB");
        let bytes = include_bytes!("../fixtures/two-material-cube.glb");
        std::fs::write(&package, b"package bytes for its own validator").unwrap();
        std::fs::write(&glb, bytes).unwrap();
        let ResourceFiles::Package(raw) = read_native_resources(&[package], true).unwrap() else {
            panic!("package must be passed to its existing importer unchanged");
        };
        assert_eq!(raw, b"package bytes for its own validator");
        let ResourceFiles::Model(model) = read_native_resources(&[glb], true).unwrap() else {
            panic!("GLB must be passed to the model loader");
        };
        assert_eq!(model.name, "Cube.GLB");
        assert_eq!(model.bytes, bytes);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_read_forwards_effect_descriptor_and_checks_its_size() {
        let directory = tempfile::tempdir().unwrap();
        let effect = directory.path().join("Source.FX");
        let bytes = br#"{"document":"example"}"#;
        std::fs::write(&effect, bytes).unwrap();
        let ResourceFiles::Effect(file) =
            read_native_resources(std::slice::from_ref(&effect), true).unwrap()
        else {
            panic!("descriptor must not go through the package or image importer");
        };
        assert_eq!(file.name, "Source.FX");
        assert_eq!(file.bytes, bytes);
        std::fs::File::create(&effect)
            .unwrap()
            .set_len(cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64 + 1)
            .unwrap();
        assert!(read_native_resources(&[effect], true).is_err());
    }
}
