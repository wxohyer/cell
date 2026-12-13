//! 预设文件 I/O 和工作台动作。求解器只消费已通过校验的配置。

use std::{collections::BTreeMap, sync::mpsc};

use anyhow::{Context, Result, ensure};
use eui::{
    Label, ListItem, ListView, Modal, TextInput, UiAction, UiActionKind, UiActionValue, WidgetId,
};
use eui_winit::{EuiApplication, HostWaker};
use serde_json::Value;

use crate::{FireEditor, preset_data, preset_exchange};

const PREFIX: &str = "fire-user-";
type SelectedFile = (String, Vec<u8>);

enum Completed {
    Delete(String, Result<()>),
    Export(Result<()>),
    Import(Result<Option<(String, Value, preset_data::LoadedPreset)>>),
    Save {
        result: Result<()>,
        document: Value,
        source: Option<String>,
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
    edit_ids: [WidgetId; 6],
    menu_target: Option<String>,
    rename: Option<String>,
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
            cancel: ["preset-save-cancel", "preset-import-cancel"].map(&id),
            sender,
            receiver,
            wake: None,
            #[cfg(not(target_arch = "wasm32"))]
            window: None,
            saved: BTreeMap::new(),
            imported: None,
            review: None,
            busy: false,
            edit_ids: [
                "personal-preset-menu",
                "personal-preset-delete",
                "personal-delete-label",
                "personal-delete-cancel",
                "personal-delete-confirm",
                "preset-save-title",
            ]
            .map(&id),
            menu_target: None,
            rename: None,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        self.saved
            .get(key)
            .or_else(|| self.imported.as_ref().filter(|value| value["id"] == key))
    }
}

impl FireEditor {
    #[cfg(not(test))]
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
                                .add_item(personal_item(key, preset_exchange::name(document)));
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

    fn preset_label(&mut self, id: WidgetId, text: &str) {
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .expect("预设标签")
                    .set_text(text);
            });
    }

    fn preset_name_dialog(&mut self, title: &str, text: String) {
        let [_, _, dialog, name, _, _, _, _] = self.personal.ids;
        self.preset_label(self.personal.edit_ids[5], title);
        self.personal_dialog(dialog, true);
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
    }

    fn route_preset_menu(&mut self, action: &UiAction) -> bool {
        let [menu, delete, label, cancel, confirm, _] = self.personal.edit_ids;
        if action.source == self.presets && action.kind == UiActionKind::ContextRequested {
            if !self.personal.busy
                && let UiActionValue::Item {
                    index,
                    key: Some(key),
                    ..
                } = &action.value
                && self.personal.saved.contains_key(key)
                && let Some(bounds) = self
                    .runtime()
                    .scene()
                    .with_widget(self.presets, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<ListView>()?
                            .item_menu_bounds(*index)
                    })
                    .flatten()
            {
                self.personal.menu_target = Some(key.clone());
                self.open_hierarchy_menu(menu, bounds.max);
            }
        } else if action.source == menu && action.kind == UiActionKind::SelectionChanged {
            if self.personal.busy {
                return true;
            }
            let command = self.hierarchy_menu_command(action);
            self.close_hierarchy_menu(menu);
            if let Some(key) = self.personal.menu_target.take()
                && let Some(document) = self.personal.saved.get(&key)
            {
                let name = preset_exchange::name(document).to_owned();
                match command.as_deref() {
                    Some("rename") => {
                        self.personal.rename = Some(key);
                        self.preset_name_dialog("重命名预设", name);
                    }
                    Some("duplicate") => match duplicate_document(document) {
                        Ok(copy) => {
                            self.personal.busy = true;
                            platform::save(copy, None, None, &self.personal);
                        }
                        Err(error) => self.lab.report_preview_error(error),
                    },
                    Some("export") => match platform::export(document.clone(), &self.personal) {
                        Ok(started) => self.personal.busy = started,
                        Err(error) => self.lab.report_preview_error(error),
                    },
                    Some("delete") => {
                        self.personal.menu_target = Some(key);
                        self.preset_label(label, &format!("删除个人预设「{name}」？"));
                        self.personal_dialog(delete, true);
                        self.runtime_mut().focus_widget(cancel);
                    }
                    _ => {}
                }
            }
        } else if (action.source == cancel && action.kind == UiActionKind::Activated)
            || (action.source == delete && action.kind == UiActionKind::Dismissed)
        {
            self.personal.menu_target = None;
            self.personal_dialog(delete, false);
        } else if action.source == confirm && action.kind == UiActionKind::Activated {
            if !self.personal.busy
                && let Some(key) = self.personal.menu_target.take()
            {
                self.personal_dialog(delete, false);
                self.personal.busy = true;
                platform::delete(key, &self.personal);
            }
        } else {
            return false;
        }
        true
    }

    pub(crate) fn route_personal_presets(&mut self, action: &UiAction) -> bool {
        if self.route_preset_menu(action) {
            return true;
        }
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
        if action.kind == UiActionKind::Dismissed && source == save_dialog {
            self.personal.rename = None;
            return true;
        }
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
                self.personal.rename = None;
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
            self.personal.rename = None;
            self.preset_name_dialog("保存到个人预设", self.preset_name.clone());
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
            if let Some(key) = self.personal.rename.clone() {
                if input.is_empty() || input.chars().count() > 120 {
                    self.lab
                        .report_preview_error(anyhow::anyhow!("预设名称须为 1 至 120 个字符"));
                } else if let Some(mut document) = self.personal.saved.get(&key).cloned() {
                    // 仅更新已保存的名称，保留当前场景及其未保存编辑。
                    document["name"] = Value::String(input);
                    self.personal.busy = true;
                    platform::save(document, Some(key), None, &self.personal);
                }
            } else {
                self.start_preset_save(input, None);
            }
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
        platform::save(document, Some(source), next, &self.personal);
    }

    pub(crate) fn poll_personal_presets(&mut self) -> bool {
        let Ok(result) = self.personal.receiver.try_recv() else {
            return false;
        };
        self.personal.busy = false;
        let [_, _, save_dialog, _, _, import_dialog, summary, _] = self.personal.ids;
        match result {
            Completed::Export(Ok(())) => self.lab.report_preview_notice("已导出个人预设"),
            Completed::Export(Err(error)) => self.lab.report_preview_error(error),
            Completed::Delete(_, Err(error)) => self.lab.report_preview_error(error),
            Completed::Delete(key, Ok(())) => {
                let removed = self.personal.saved.remove(&key);
                if self
                    .personal
                    .imported
                    .as_ref()
                    .is_some_and(|value| value["id"] == key)
                {
                    self.personal.imported = None;
                }
                if self.preset == key
                    && let Some(mut document) = removed
                {
                    // 删除库条目后，当前场景继续作为未保存的模拟使用。
                    self.preset = format!("fire-detached-{}", WidgetId::new_v4());
                    document["id"] = Value::String(self.preset.clone());
                    self.personal.imported = Some(document);
                }
                let list = self.presets;
                self.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(list, |widget| {
                        let list = widget
                            .as_any_mut()
                            .downcast_mut::<ListView>()
                            .expect("预设列表");
                        let retained = list
                            .items()
                            .iter()
                            .filter(|item| item.key != key)
                            .cloned()
                            .collect::<Vec<_>>();
                        list.clear_items();
                        for item in retained {
                            list.add_item(item);
                        }
                    });
                self.project_preset_selection();
                self.lab.report_preview_notice("已删除个人预设");
            }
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
                let Some(key) = document["id"].as_str().map(str::to_owned) else {
                    self.lab
                        .report_preview_error(anyhow::anyhow!("已保存的预设缺少标识"));
                    return true;
                };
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
                            list.add_item(personal_item(&key, &name));
                        }
                    });
                if source.as_deref() == Some(self.preset.as_str()) {
                    self.preset = key;
                    self.preset_name = name;
                    self.project_preset_selection();
                }
                let renamed = self.personal.rename.take().is_some();
                self.personal_dialog(save_dialog, false);
                if let Some((document, loaded)) = next {
                    self.personal_dialog(import_dialog, false);
                    let Some(key) = document["id"].as_str().map(str::to_owned) else {
                        self.lab
                            .report_preview_error(anyhow::anyhow!("导入的预设缺少标识"));
                        return true;
                    };
                    let name = preset_exchange::name(&document).to_owned();
                    match self.install_preset(key, name, loaded) {
                        Ok(()) => {
                            self.personal.imported = Some(document);
                            self.lab.report_preview_notice("已打开导入的预设");
                        }
                        Err(error) => self.lab.report_preview_error(error),
                    }
                } else {
                    self.lab.report_preview_notice(if source.is_none() {
                        "已复制个人预设"
                    } else if renamed {
                        "已重命名个人预设"
                    } else {
                        "预设已保存到本机"
                    });
                }
            }
        }
        true
    }
}

fn personal_item(key: &str, name: &str) -> ListItem {
    let mut item = ListItem::new(name).with_key(key).with_secondary("个人预设");
    item.menu = true;
    item
}

fn duplicate_document(document: &Value) -> Result<Value> {
    preset_data::imported(document)?;
    let mut copy = document.clone();
    let name: String = preset_exchange::name(document)
        .trim()
        .chars()
        .take(117)
        .collect();
    copy["name"] = Value::String(format!("{} 副本", name.trim_end()));
    copy["id"] = Value::String(fresh_key());

    // 对象也换用独立标识，力场仍指向副本中的对应发射器。
    let mut emitter_ids = BTreeMap::new();
    for emitter in copy["emitters"]
        .as_array_mut()
        .context("已校验的发射器列表缺失")?
    {
        let id = WidgetId::new_v4().to_string();
        let original_id = emitter["id"].as_str().context("已校验的发射器标识缺失")?;
        emitter_ids.insert(original_id.to_owned(), id.clone());
        emitter["id"] = Value::String(id);
    }
    for force in copy["forces"]
        .as_array_mut()
        .context("已校验的力场列表缺失")?
    {
        force["id"] = Value::String(WidgetId::new_v4().to_string());
        if let Some(targets) = force["targets"].as_array_mut() {
            for target in targets {
                let original = target.as_str().context("已校验的力场目标缺失")?;
                let mapped = emitter_ids
                    .get(original)
                    .context("力场目标引用了未知发射器")?;
                *target = Value::String(mapped.clone());
            }
        }
    }
    for collider in copy["colliders"]
        .as_array_mut()
        .context("已校验的碰撞体列表缺失")?
    {
        collider["id"] = Value::String(WidgetId::new_v4().to_string());
    }
    Ok(copy)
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

fn export_filename(document: &Value) -> String {
    let name: String = preset_exchange::name(document)
        .chars()
        .take(60)
        .map(|ch| {
            if ch.is_control() || "/\\:*?\"<>|".contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let name = name.trim_matches(|ch: char| ch == '.' || ch.is_whitespace());
    // 固定前缀可避开 Windows 保留设备名，也能区分库内文件。
    format!("Fire Pro - {name}.json")
}

fn export_bytes(document: &Value) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(document)?;
    ensure!(
        bytes.len() as u64 <= preset_exchange::CONFIG_LIMIT,
        "预设配置大于 2 MiB"
    );
    Ok(bytes)
}

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use super::*;
    use std::{
        fs,
        io::Write,
        path::{Path, PathBuf},
    };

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

    #[cfg(not(test))]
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
        dialog = attach_parent(dialog, state)?;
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

    fn attach_parent(dialog: rfd::FileDialog, state: &PersonalPresets) -> Result<rfd::FileDialog> {
        if let Some(window) = &state.window {
            let parent = eui_winit::native_dialog::parent(window).map_err(anyhow::Error::msg)?;
            Ok(dialog.set_parent(parent.as_ref()))
        } else {
            Ok(dialog)
        }
    }

    pub(super) fn export(document: Value, state: &PersonalPresets) -> Result<bool> {
        let dialog = rfd::FileDialog::new()
            .set_title("导出个人预设")
            .set_file_name(export_filename(&document))
            .add_filter("JSON", &["json"]);
        let Some(path) = attach_parent(dialog, state)?.save_file() else {
            return Ok(false);
        };
        let sender = state.sender.clone();
        let wake = state.wake.clone();
        std::thread::spawn(move || {
            let result = export_bytes(&document)
                .and_then(|bytes| write_atomically(&path, &bytes))
                .context("无法导出个人预设");
            let _ = sender.send(Completed::Export(result));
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
        write_atomically(
            &folder.join(format!("{key}.json")),
            &export_bytes(document)?,
        )
    }

    fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
        let folder = path.parent().context("文件没有上级目录")?;
        let temp = folder.join(format!(".{}.tmp", WidgetId::new_v4()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(super) fn delete(key: String, state: &PersonalPresets) {
        let sender = state.sender.clone();
        let wake = state.wake.clone();
        std::thread::spawn(move || {
            let result = (|| {
                ensure!(valid_key(&key), "无效的预设标识");
                fs::remove_file(directory()?.join(format!("{key}.json")))?;
                Ok(())
            })();
            let _ = sender.send(Completed::Delete(key, result));
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub(super) fn save(
        document: Value,
        source: Option<String>,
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

    pub(super) fn export(document: Value, state: &PersonalPresets) -> Result<bool> {
        let bytes = export_bytes(&document)?;
        let filename = export_filename(&document);
        let sender = state.sender.clone();
        let wake = state.wake.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let result = async {
                if let Some(file) = rfd::AsyncFileDialog::new()
                    .set_file_name(filename)
                    .save_file()
                    .await
                {
                    file.write(&bytes).await.context("无法导出个人预设")?;
                }
                Ok(())
            }
            .await;
            let _ = sender.send(Completed::Export(result));
            if let Some(wake) = wake {
                wake();
            }
        });
        Ok(true)
    }

    fn storage() -> Result<web_sys::Storage> {
        web_sys::window()
            .context("没有浏览器窗口")?
            .local_storage()
            .map_err(|_| anyhow::anyhow!("无法访问浏览器预设存储"))?
            .context("浏览器未提供预设存储")
    }

    #[cfg(not(test))]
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

    pub(super) fn delete(key: String, state: &PersonalPresets) {
        let result = storage().and_then(|storage| {
            storage
                .remove_item(&key)
                .map_err(|_| anyhow::anyhow!("无法删除浏览器预设"))
        });
        let _ = state.sender.send(Completed::Delete(key, result));
        if let Some(wake) = &state.wake {
            wake();
        }
    }

    pub(super) fn save(
        document: Value,
        source: Option<String>,
        next: Option<(Value, preset_data::LoadedPreset)>,
        state: &PersonalPresets,
    ) {
        let result = (|| {
            let data = serde_json::to_string(&document)?;
            ensure!(
                data.len() as u64 <= preset_exchange::CONFIG_LIMIT,
                "预设配置大于 2 MiB"
            );
            let key = document["id"].as_str().context("预设标识缺失")?;
            storage()?.set_item(key, &data)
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

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{ContextMenu, SemanticsAction, UiInputFrame, UiSelectionKey};
    use math::Vec2;

    #[test]
    fn exported_preset_imports_disabled_wind_with_its_target() {
        let editor = FireEditor::init();
        let mut original = preset_exchange::snapshot(&editor, &fresh_key(), "营火").unwrap();
        original["forces"][0]["targets"] = serde_json::json!([original["emitters"][0]["id"]]);
        let mut copy = duplicate_document(&original).unwrap();
        copy["forces"][0]["options"]["active"] = Value::Bool(false);

        let (filename, imported, loaded) =
            import_file((export_filename(&copy), export_bytes(&copy).unwrap())).unwrap();
        assert_eq!(filename, "Fire Pro - 营火 副本.json");
        assert_eq!(imported["id"], copy["id"]);
        assert_eq!(imported["name"], copy["name"]);
        let wind = loaded.scene.force(loaded.forces[0].0).unwrap();
        assert!(!wind.options().active);
        assert_eq!(
            loaded.scene.force_targets(loaded.forces[0].0),
            Some(&[loaded.emitters[0].0][..])
        );
    }

    #[test]
    fn duplicate_keeps_the_scene_and_remaps_object_ids() {
        let mut editor = FireEditor::init();
        let key = fresh_key();
        let mut original = preset_exchange::snapshot(&editor, &key, "测试预设").unwrap();
        let emitter = original["emitters"][0]["id"].clone();
        original["forces"][0]["targets"] = serde_json::json!([emitter.clone()]);

        let copy = duplicate_document(&original).unwrap();
        let copy_key = copy["id"].as_str().unwrap().to_owned();
        assert!(valid_key(&copy_key));
        assert_ne!(copy_key, key);
        assert_eq!(copy["name"], "测试预设 副本");
        assert_eq!(copy["simulation"], original["simulation"]);
        assert_eq!(copy["camera"], original["camera"]);
        assert_ne!(copy["emitters"][0]["id"], emitter);
        assert_ne!(copy["forces"][0]["id"], original["forces"][0]["id"]);
        assert_eq!(copy["forces"][0]["targets"][0], copy["emitters"][0]["id"]);
        let loaded = preset_data::imported(&copy).unwrap();
        assert_eq!(
            loaded.scene.force_targets(loaded.forces[0].0),
            Some(&[loaded.emitters[0].0][..])
        );

        editor
            .personal
            .sender
            .send(Completed::Save {
                result: Ok(()),
                document: copy,
                source: None,
                next: None,
            })
            .unwrap();
        assert!(editor.poll_personal_presets());
        assert!(editor.personal.saved.contains_key(&copy_key));
        assert_eq!(editor.preset, crate::preset_catalog::CAMPFIRE);
    }

    #[test]
    fn personal_preset_menu_opens_rename_and_delete_without_selecting_the_row() {
        let mut editor = FireEditor::init();
        let key = fresh_key();
        let document = preset_exchange::snapshot(&editor, &key, "菜单验收").unwrap();
        editor.personal.saved.insert(key.clone(), document);
        let list = editor.presets;
        let row = editor
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(list, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ListView>()
                    .unwrap()
                    .add_item(personal_item(&key, "菜单验收"))
            })
            .unwrap();
        let viewport = Vec2::new(1320., 900.);
        let frame = editor.update(&UiInputFrame::default(), viewport);
        editor.process_frame(frame, viewport);

        let [menu, delete, _, cancel, _, _] = editor.personal.edit_ids;
        for command in ["rename", "delete"] {
            // 从列表的正式辅助技术入口取得动作，避免绕过行菜单事件。
            let update = editor
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(list, |widget| {
                    widget.perform_semantics_action(row, &SemanticsAction::ShowContextMenu)
                })
                .flatten()
                .unwrap();
            assert!(editor.route(&update.actions[0]));
            let (index, id) = editor
                .runtime()
                .scene()
                .with_widget(menu, |widget| {
                    let menu = widget.as_any().downcast_ref::<ContextMenu>().unwrap();
                    assert!(menu.is_visible());
                    let (index, item) = menu
                        .items()
                        .iter()
                        .enumerate()
                        .find(|(_, item)| item.key.as_deref() == Some(command))
                        .unwrap();
                    (index, item.id)
                })
                .unwrap();
            assert!(editor.route(
                &UiAction::new(menu, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::StableId(id))
                    },
                )
            ));
            let (dialog, close) = if command == "rename" {
                (editor.personal.ids[2], editor.personal.cancel[0])
            } else {
                (delete, cancel)
            };
            assert_eq!(
                editor.runtime().scene().with_widget(dialog, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Modal>()
                        .unwrap()
                        .is_visible()
                }),
                Some(true)
            );
            assert!(editor.route(&UiAction::new(close, UiActionKind::Activated)));
            assert_eq!(editor.preset, crate::preset_catalog::CAMPFIRE);
            assert!(editor.personal.saved.contains_key(&key));
        }
    }
}
