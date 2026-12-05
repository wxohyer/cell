//! 预设文件 I/O 和工作台动作。求解器只消费已通过校验的配置。

use std::{collections::BTreeMap, sync::mpsc};

use anyhow::{Context, Result, ensure};
use eui::{Label, ListItem, ListView, Modal, TextInput, UiAction, UiActionKind, WidgetId};
use eui_winit::{EuiApplication, HostWaker};
use serde_json::Value;

use crate::{FireEditor, preset_data, preset_exchange};

const PREFIX: &str = "fire-user-";
type SelectedFile = (String, Vec<u8>);

enum Completed {
    Import(Result<Option<(String, Value, preset_data::LoadedPreset)>>),
    Save {
        result: Result<()>,
        document: Value,
        source: String,
        next: Option<(Value, preset_data::LoadedPreset)>,
    },
}

pub(crate) struct PersonalPresets {
    ids: [WidgetId; 8],
    cancel: [WidgetId; 2],
    sender: mpsc::Sender<Completed>,
    receiver: mpsc::Receiver<Completed>,
    pub(crate) wake: Option<HostWaker>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) window: Option<eui_winit::NativeHostWindow>,
    saved: BTreeMap<String, Value>,
    imported: Option<Value>,
    review: Option<(Value, preset_data::LoadedPreset)>,
    busy: bool,
}

impl PersonalPresets {
    pub(crate) fn new(id: impl Fn(&str) -> WidgetId) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            ids: [
                "preset-import",
                "preset-save",
                "preset-save-dialog",
                "preset-save-name",
                "preset-save-confirm",
                "preset-import-dialog",
                "preset-import-review",
                "preset-import-confirm",
            ]
            .map(&id),
            cancel: ["preset-save-cancel", "preset-import-cancel"].map(id),
            sender,
            receiver,
            wake: None,
            #[cfg(not(target_arch = "wasm32"))]
            window: None,
            saved: BTreeMap::new(),
            imported: None,
            review: None,
            busy: false,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        self.saved
            .get(key)
            .or_else(|| self.imported.as_ref().filter(|value| value["id"] == key))
    }
}

impl FireEditor {
    pub(crate) fn load_personal_presets(&mut self) {
        match platform::load() {
            Ok(saved) => {
                self.personal.saved = saved;
                for document in self.personal.saved.values() {
                    let key = document["id"].as_str().unwrap_or_default();
                    let presets = self.presets;
                    self.lab
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(presets, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<ListView>()
                                .expect("预设列表")
                                .add_item(
                                    ListItem::new(preset_exchange::name(document))
                                        .with_key(key)
                                        .with_secondary("个人预设"),
                                );
                        });
                }
            }
            Err(error) => self.lab.report_preview_error(error),
        }
    }

    fn personal_dialog(&mut self, id: WidgetId, visible: bool) {
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Modal>()
                    .expect("预设对话框")
                    .set_visible(visible);
            });
    }

    pub(crate) fn route_personal_presets(&mut self, action: &UiAction) -> bool {
        let [
            import,
            save,
            save_dialog,
            name,
            confirm_save,
            review,
            _,
            confirm_import,
        ] = self.personal.ids;
        let source = action.source;
        if action.kind == UiActionKind::Dismissed && source == review {
            self.personal.review = None;
            return true;
        }
        if action.kind != UiActionKind::Activated
            && !(source == name && action.kind == UiActionKind::Submitted)
        {
            return false;
        }
        if let Some(index) = self.personal.cancel.iter().position(|&id| id == source) {
            if !self.personal.busy {
                self.personal_dialog([save_dialog, review][index], false);
                self.personal.review = None;
            }
            return true;
        }
        if ![import, save, name, confirm_save, confirm_import].contains(&source) {
            return false;
        }
        if self.personal.busy {
            return true;
        }
        if source == import {
            match platform::pick(&self.personal) {
                Ok(started) => self.personal.busy = started,
                Err(error) => self.lab.report_preview_error(error),
            }
        } else if source == save {
            self.personal_dialog(save_dialog, true);
            let text = self.preset_name.clone();
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(name, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<TextInput>()
                        .expect("预设名称");
                    input.set_text_silent(text);
                    input.select_all();
                });
            self.runtime_mut().focus_widget(name);
        } else if source == confirm_import {
            if let Some((value, loaded)) = self.personal.review.take() {
                self.start_preset_save(self.preset_name.clone(), Some((value, loaded)));
            }
        } else {
            let input = self
                .runtime()
                .scene()
                .with_widget(name, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<TextInput>()
                        .expect("预设名称")
                        .text()
                        .trim()
                        .to_owned()
                })
                .unwrap_or_default();
            self.start_preset_save(input, None);
        }
        true
    }

    fn start_preset_save(
        &mut self,
        name: String,
        next: Option<(Value, preset_data::LoadedPreset)>,
    ) {
        let key = if self.preset.starts_with(PREFIX) {
            self.preset.clone()
        } else {
            fresh_key()
        };
        let document = match preset_exchange::snapshot(self, &key, &name) {
            Ok(document) => document,
            Err(error) => {
                self.lab.report_preview_error(error);
                if let Some(next) = next {
                    self.personal.review = Some(next);
                }
                return;
            }
        };
        let source = self.preset.clone();
        self.personal.busy = true;
        platform::save(document, source, next, &self.personal);
    }

    pub(crate) fn poll_personal_presets(&mut self) -> bool {
        let Ok(result) = self.personal.receiver.try_recv() else {
            return false;
        };
        self.personal.busy = false;
        let [_, _, save_dialog, _, _, import_dialog, summary, _] = self.personal.ids;
        match result {
            Completed::Import(Ok(Some((file, mut document, loaded)))) => {
                let caption = format!("{} · {file}", preset_exchange::name(&document));
                document["id"] = Value::String(fresh_key());
                self.personal.review = Some((document, loaded));
                self.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(summary, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<Label>()
                            .expect("导入摘要")
                            .set_text(caption);
                    });
                self.personal_dialog(import_dialog, true);
            }
            Completed::Import(Ok(None)) => {}
            Completed::Import(Err(error)) => self.lab.report_preview_error(error),
            Completed::Save {
                result: Err(error),
                next,
                ..
            } => {
                if let Some(next) = next {
                    self.personal.review = Some(next);
                }
                self.lab.report_preview_error(error);
            }
            Completed::Save {
                result: Ok(()),
                document,
                source,
                next,
            } => {
                let key = document["id"]
                    .as_str()
                    .expect("已保存的预设标识")
                    .to_owned();
                let name = preset_exchange::name(&document).to_owned();
                self.personal.saved.insert(key.clone(), document);
                let list = self.presets;
                self.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(list, |widget| {
                        let list = widget
                            .as_any_mut()
                            .downcast_mut::<ListView>()
                            .expect("预设列表");
                        if let Some(item) = list.items_mut().iter_mut().find(|item| item.key == key)
                        {
                            item.label.clone_from(&name);
                        } else {
                            list.add_item(
                                ListItem::new(&name)
                                    .with_key(&key)
                                    .with_secondary("个人预设"),
                            );
                        }
                    });
                if self.preset == source {
                    self.preset = key;
                    self.preset_name = name;
                    self.project_preset_selection();
                }
                self.personal_dialog(save_dialog, false);
                if let Some((document, loaded)) = next {
                    self.personal_dialog(import_dialog, false);
                    let key = document["id"].as_str().expect("导入的预设标识").to_owned();
                    let name = preset_exchange::name(&document).to_owned();
                    match self.install_preset(key, name, loaded) {
                        Ok(()) => {
                            self.personal.imported = Some(document);
                            self.lab.report_preview_notice("已打开导入的预设");
                        }
                        Err(error) => self.lab.report_preview_error(error),
                    }
                } else {
                    self.lab.report_preview_notice("预设已保存到本机");
                }
            }
        }
        true
    }
}

fn fresh_key() -> String {
    format!("{PREFIX}{}", WidgetId::new_v4())
}

fn valid_key(key: &str) -> bool {
    key.strip_prefix(PREFIX)
        .is_some_and(|value| WidgetId::parse_str(value).is_ok())
}

fn import_file((name, bytes): SelectedFile) -> Result<(String, Value, preset_data::LoadedPreset)> {
    let document = preset_exchange::import(&name, &bytes)?;
    let loaded = preset_data::imported(&document)?;
    Ok((name, document, loaded))
}

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use super::*;
    use std::{fs, io::Write, path::PathBuf};

    fn directory() -> Result<PathBuf> {
        if let Some(path) = std::env::var_os("CELL_FIRE_EDITOR_PRESET_DIR") {
            return Ok(path.into());
        }
        #[cfg(target_os = "macos")]
        let root = std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Library/Application Support"));
        #[cfg(target_os = "windows")]
        let root = std::env::var_os("APPDATA").map(PathBuf::from);
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let root = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            });
        Ok(root
            .context("无法定位个人预设目录")?
            .join("Cell/Fire Editor/Presets"))
    }

    pub(super) fn load() -> Result<BTreeMap<String, Value>> {
        let mut result = BTreeMap::new();
        let entries = match fs::read_dir(directory()?) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(result),
            Err(error) => return Err(error.into()),
        };
        for entry in entries.take(512).flatten() {
            let path = entry.path();
            let Some(key) = path
                .file_stem()
                .and_then(|value| value.to_str())
                .filter(|key| valid_key(key))
            else {
                continue;
            };
            if path.extension().is_some_and(|ext| ext == "json")
                && entry.file_type().is_ok_and(|ty| ty.is_file())
                && let Ok(file) = fs::File::open(&path)
                && let Ok(bytes) =
                    preset_exchange::bounded_read(file, preset_exchange::CONFIG_LIMIT)
                && let Ok(document) = serde_json::from_slice::<Value>(&bytes)
                && document["id"] == key
            {
                result.insert(key.to_owned(), document);
            }
        }
        Ok(result)
    }

    pub(super) fn pick(state: &PersonalPresets) -> Result<bool> {
        let mut dialog = rfd::FileDialog::new()
            .set_title("导入 Fire Pro 预设")
            .add_filter("Fire Pro", &["json", "js", "zip"]);
        let parent = state
            .window
            .as_ref()
            .map(eui_winit::native_dialog::parent)
            .transpose()
            .map_err(anyhow::Error::msg)?;
        if let Some(parent) = &parent {
            dialog = dialog.set_parent(parent.as_ref());
        }
        let Some(path) = dialog.pick_file() else {
            return Ok(false);
        };
        let sender = state.sender.clone();
        let wake = state.wake.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let name = path
                    .file_name()
                    .context("文件没有名称")?
                    .to_string_lossy()
                    .into_owned();
                let bytes = preset_exchange::bounded_read(
                    fs::File::open(path)?,
                    preset_exchange::FILE_LIMIT,
                )?;
                import_file((name, bytes)).map(Some)
            })();
            let _ = sender.send(Completed::Import(result));
            if let Some(wake) = wake {
                wake();
            }
        });
        Ok(true)
    }

    fn write(document: &Value) -> Result<()> {
        let key = document["id"]
            .as_str()
            .filter(|key| valid_key(key))
            .context("无效的预设标识")?;
        let folder = directory()?;
        fs::create_dir_all(&folder)?;
        let bytes = serde_json::to_vec_pretty(document)?;
        ensure!(
            bytes.len() as u64 <= preset_exchange::CONFIG_LIMIT,
            "预设配置大于 2 MiB"
        );
        let temp = folder.join(format!(".{}.tmp", WidgetId::new_v4()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, folder.join(format!("{key}.json")))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(super) fn save(
        document: Value,
        source: String,
        next: Option<(Value, preset_data::LoadedPreset)>,
        state: &PersonalPresets,
    ) {
        let sender = state.sender.clone();
        let wake = state.wake.clone();
        std::thread::spawn(move || {
            let result = write(&document);
            let _ = sender.send(Completed::Save {
                result,
                document,
                source,
                next,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
    }
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use super::*;

    fn storage() -> Result<web_sys::Storage> {
        web_sys::window()
            .context("没有浏览器窗口")?
            .local_storage()
            .map_err(|_| anyhow::anyhow!("无法访问浏览器预设存储"))?
            .context("浏览器未提供预设存储")
    }

    pub(super) fn load() -> Result<BTreeMap<String, Value>> {
        let storage = storage()?;
        let count = storage
            .length()
            .map_err(|_| anyhow::anyhow!("读取预设目录失败"))?;
        let mut result = BTreeMap::new();
        for i in 0..count.min(512) {
            if let Ok(Some(key)) = storage.key(i)
                && valid_key(&key)
                && let Ok(Some(text)) = storage.get_item(&key)
                && text.len() as u64 <= preset_exchange::CONFIG_LIMIT
                && let Ok(document) = serde_json::from_str::<Value>(&text)
                && document["id"] == key
            {
                result.insert(key, document);
            }
        }
        Ok(result)
    }

    pub(super) fn pick(state: &PersonalPresets) -> Result<bool> {
        let sender = state.sender.clone();
        let wake = state.wake.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let result = async {
                let Some(file) = rfd::AsyncFileDialog::new()
                    .add_filter("Fire Pro", &["json", "js", "zip"])
                    .pick_file()
                    .await
                else {
                    return Ok(None);
                };
                ensure!(
                    file.inner().size() <= preset_exchange::FILE_LIMIT as f64,
                    "导入文件大于 50 MiB"
                );
                let bytes = wasm_bindgen_futures::JsFuture::from(file.inner().array_buffer())
                    .await
                    .map_err(|_| anyhow::anyhow!("读取预设文件失败"))?;
                import_file((file.file_name(), js_sys::Uint8Array::new(&bytes).to_vec())).map(Some)
            }
            .await;
            let _ = sender.send(Completed::Import(result));
            if let Some(wake) = wake {
                wake();
            }
        });
        Ok(true)
    }

    pub(super) fn save(
        document: Value,
        source: String,
        next: Option<(Value, preset_data::LoadedPreset)>,
        state: &PersonalPresets,
    ) {
        let result = (|| {
            let data = serde_json::to_string(&document)?;
            ensure!(
                data.len() as u64 <= preset_exchange::CONFIG_LIMIT,
                "预设配置大于 2 MiB"
            );
            storage()?
                .set_item(document["id"].as_str().expect("预设标识"), &data)
                .map_err(|_| anyhow::anyhow!("无法保存到浏览器预设库"))
        })();
        let _ = state.sender.send(Completed::Save {
            result,
            document,
            source,
            next,
        });
        if let Some(wake) = &state.wake {
            wake();
        }
    }
}
