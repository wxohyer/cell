//! Declarative page mounting and projection. Reconciliation never replaces an edit buffer.
use super::*;
fn text(ui: &mut eui::DeclarativeUi, id: WidgetId, value: impl Into<String>) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<Label>()
                .unwrap()
                .set_text(value);
        });
}
fn input(ui: &mut eui::DeclarativeUi, id: WidgetId, value: impl Into<String>) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<TextInput>()
                .unwrap()
                .set_text(value);
        });
}
fn enabled(ui: &mut eui::DeclarativeUi, id: WidgetId, value: bool) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<Button>()
                .unwrap()
                .set_enabled(value);
        });
}
fn visible(ui: &mut eui::DeclarativeUi, id: WidgetId, shown: bool) {
    let state = if shown {
        eui::WidgetVisibility::Visible
    } else {
        eui::WidgetVisibility::Collapsed
    };
    if ui.runtime().scene().with_widget(id, |w| w.visibility()) != Some(state) {
        ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Visibility>()
                .unwrap()
                .set_visibility(state);
        });
    }
}
fn icon_ref(value: &str) -> &'static str {
    match value {
        "book" => "cell/resources/project-book",
        "simulation" => "cell/resources/project-simulation",
        "presentation" => "cell/editor/preview",
        _ => "cell/resources/mesh-box",
    }
}
impl CellEditor {
    pub(super) fn mount_project_settings_form(&mut self) -> Result<(), String> {
        let mut template = TEMPLATE
            .with(|p| {
                p.instantiate(
                    &eui::WidgetFactoryRegistry::new(),
                    &self.declarative.theme(),
                )
            })
            .map_err(|e| e.to_string())?;
        let id = |name| {
            template
                .id(name)
                .ok_or_else(|| format!("项目设置缺少控件：{name}"))
        };
        let ids = FormIds {
            navigation: id("settings-navigation")?,
            pages: id("settings-pages")?,
            scroll: id("settings-scroll")?,
            heading: id("settings-heading")?,
            subheading: id("settings-subheading")?,
            name: id("settings-name")?,
            author: id("settings-author")?,
            description: id("settings-description")?,
            version: id("settings-version")?,
            raytracing_enabled: id("settings-raytracing-enabled")?,
            icon: id("settings-icon")?,
            icon_preview: id("settings-icon-preview")?,
            project_name: id("settings-project-name")?,
            location: id("settings-location")?,
            project_id: id("settings-project-id")?,
            name_error: id("settings-name-error")?,
            choice: id("main-choice")?,
            kind: id("main-kind")?,
            path: id("main-path")?,
            locate: id("main-locate")?,
            clear: id("main-clear")?,
            status: id("settings-status")?,
            apply: id("settings-save")?,
            refresh: id("settings-refresh")?,
            discard: id("settings-discard")?,
            notice: id("settings-notice-visible")?,
            notice_text: id("settings-notice-text")?,
            reload: id("settings-reload")?,
            reload_visible: id("settings-reload-visible")?,
        };
        let key = self
            .project_settings
            .key
            .as_ref()
            .ok_or("项目设置缺少页签身份")?
            .clone();
        let root = template.take_root();
        let mounted = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.editor_documents.tabs, |w| {
                let grid = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>().unwrap();
                let group = grid.active_group_key().unwrap_or("main").to_owned();
                if grid.group_count() == 0 {
                    grid.add_group(&group);
                }
                grid.add_view(
                    &group,
                    WorkbenchView::new(&key, "项目设置", root)
                        .closable(true)
                        .with_icon(eui::IconRef::from_static("cell/editor/settings")),
                ) && grid.set_active_view(&group, &key)
            })
            .unwrap_or(false);
        if !mounted {
            return Err("无法挂载项目设置页签".into());
        }
        self.project_settings.form = Some(ids);
        self.project_settings.template = Some(template);
        self.project_settings.tab_dirty = None;
        self.project_settings.read_failed = false;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(ids.navigation, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::TreeView>()
                    .unwrap()
                    .set_selected_keys(&["basic".into()], Some("basic"));
            });
        input(
            &mut self.declarative,
            ids.location,
            "项目根目录 / project.json",
        );
        if let Some((project, _)) = self.project_settings.owner {
            input(&mut self.declarative, ids.project_id, project.to_string());
        }
        self.sync_project_settings_form();
        Ok(())
    }
    pub(super) fn populate_project_settings_fields(&mut self) {
        let Some(ids) = self.project_settings.form else {
            return;
        };
        let Some(draft) = self.project_settings.draft.as_ref() else {
            return;
        };
        for (id, value) in [
            (ids.name, &draft.name),
            (ids.author, &draft.author),
            (ids.description, &draft.description),
            (ids.version, &draft.version),
        ] {
            input(&mut self.declarative, id, value.clone());
        }
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.raytracing_enabled, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Checkbox>()
                    .unwrap()
                    .set_checked(draft.raytracing_enabled);
            });
        let mut options = vec![SelectOption::new("none", "未设置主入口")];
        if let Some(snapshot) = &self.project_settings.snapshot {
            options.extend(snapshot.assets.iter().map(|asset| {
                SelectOption::new(
                    asset.asset.to_string(),
                    asset.relative_path.as_str().rsplit_once('/').map_or_else(
                        || asset.display_name.clone(),
                        |(directory, _)| format!("{} · {}", asset.display_name, directory),
                    ),
                )
            }));
            if let Some(main) = draft.main
                && !snapshot.assets.iter().any(|asset| asset.asset == main)
            {
                options.push(SelectOption::new(
                    main.to_string(),
                    "当前主入口（需先载入文件更改）",
                ));
            }
        }
        let selection = draft
            .main
            .map_or_else(|| "none".into(), |id| id.to_string());
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.choice, |w| {
                let select = w.as_any_mut().downcast_mut::<Select>().unwrap();
                select.set_option_items(options);
                select.set_value(Some(&selection));
            });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.icon, |w| {
                w.as_any_mut()
                    .downcast_mut::<Select>()
                    .unwrap()
                    .set_value(Some(&draft.icon));
            });
        self.sync_project_settings_form();
    }
    pub(super) fn settings_fields_editable(&self) -> bool {
        self.project_settings.snapshot.as_ref().is_some_and(|s| {
            self.settings_lease_current(s.lease)
                && !s.settings.read_only
                && s.settings.external_settings.is_none()
        }) && self.project_controller.has_project_write_access()
            && self.project_settings.pending.is_none()
            && self.project_settings.writing.is_none()
    }
    pub(super) fn sync_project_settings_form(&mut self) {
        let Some(ids) = self.project_settings.form else {
            return;
        };
        let busy = self.project_settings.pending.is_some()
            || self.project_settings.writing.is_some()
            || self.project_settings.tasks.is_pending();
        let editable = self.settings_fields_editable();
        let dirty = self.project_settings.dirty();
        let writable = self.project_controller.has_project_write_access();
        let external = self
            .project_settings
            .snapshot
            .as_ref()
            .is_some_and(|s| s.settings.external_settings.is_some());
        let read_only = self
            .project_settings
            .snapshot
            .as_ref()
            .is_some_and(|s| s.settings.read_only);
        let validation = self
            .project_settings
            .draft
            .as_ref()
            .and_then(|draft| draft.validate().err());
        let valid = self.project_settings.draft.is_some() && validation.is_none();
        for id in [ids.name, ids.author, ids.description, ids.version] {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<TextInput>()
                        .unwrap()
                        .set_read_only(!editable);
                });
        }
        for id in [ids.choice, ids.icon] {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<Select>()
                        .unwrap()
                        .set_enabled(editable);
                });
        }
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.raytracing_enabled, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Checkbox>()
                    .unwrap()
                    .set_enabled(editable);
            });
        enabled(
            &mut self.declarative,
            ids.apply,
            editable && dirty && valid && !self.project_settings.stale,
        );
        enabled(&mut self.declarative, ids.discard, dirty && !busy);
        enabled(&mut self.declarative, ids.refresh, !busy);
        enabled(
            &mut self.declarative,
            ids.reload,
            external && writable && !busy,
        );
        {
            let (id, shown) = (ids.reload_visible, external);
            visible(&mut self.declarative, id, shown);
        }
        let notice = if self.project_settings.read_failed || self.project_settings.stale {
            self.project_settings.status.clone()
        } else if external {
            "检测到 project.json 的外部修改。点击“载入文件更改”后再编辑；其它未保存文档会保留。"
                .into()
        } else {
            String::new()
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.notice_text, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Typography>()
                    .unwrap()
                    .set_text(&notice);
            });
        visible(&mut self.declarative, ids.notice, !notice.is_empty());
        let status = if let Some(validation) = validation {
            validation
        } else if read_only {
            "只读项目：可以查看设置，不能保存".to_owned()
        } else if dirty
            && !busy
            && !self.project_settings.stale
            && !self.project_settings.read_failed
        {
            "有未保存的更改".into()
        } else {
            self.project_settings.status.clone()
        };
        text(&mut self.declarative, ids.status, status);
        let main = self.project_settings.draft.as_ref().and_then(|d| d.main);
        let asset = self
            .project_settings
            .snapshot
            .as_ref()
            .and_then(|s| s.assets.iter().find(|asset| Some(asset.asset) == main));
        text(
            &mut self.declarative,
            ids.kind,
            asset.map_or_else(
                || {
                    if main.is_some() {
                        "入口信息待载入，请先处理文件变更".into()
                    } else {
                        "未设置主入口".into()
                    }
                },
                |asset| format!("入口类型：{}", kind_name(&asset.kind)),
            ),
        );
        text(
            &mut self.declarative,
            ids.path,
            asset.map_or("", |asset| asset.relative_path.as_str()),
        );
        enabled(&mut self.declarative, ids.locate, asset.is_some() && !busy);
        enabled(&mut self.declarative, ids.clear, main.is_some() && editable);
        if let Some(draft) = &self.project_settings.draft {
            text(
                &mut self.declarative,
                ids.project_name,
                if draft.name.is_empty() {
                    "未命名项目"
                } else {
                    &draft.name
                },
            );
            text(
                &mut self.declarative,
                ids.name_error,
                if draft.name.trim().is_empty() {
                    "项目名称不能为空"
                } else {
                    ""
                },
            );
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(ids.icon_preview, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Icon>()
                        .unwrap()
                        .set_ref(Some(eui::IconRef::from_static(icon_ref(&draft.icon))));
                });
        }
        if self.project_settings.tab_dirty != Some(dirty) {
            if let Some(key) = self.project_settings.key.clone() {
                self.declarative.runtime_mut().scene_mut().with_widget_mut(
                    self.editor_documents.tabs,
                    |w| {
                        w.visit_all_children_mut(&mut |child| {
                            if let Some(tabs) = child.as_any_mut().downcast_mut::<eui::TabView>() {
                                for page in tabs.pages_mut() {
                                    if page.key() == Some(key.as_str()) {
                                        page.set_title(if dirty {
                                            "项目设置 · 未保存"
                                        } else {
                                            "项目设置"
                                        });
                                    }
                                }
                            }
                        });
                    },
                );
            }
            self.project_settings.tab_dirty = Some(dirty);
        }
    }
    pub(super) fn set_settings_page(&mut self, key: &str) {
        if !matches!(key, "basic" | "entry") {
            return;
        }
        let Some(ids) = self.project_settings.form else {
            return;
        };
        let changed = self
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.pages, |w| {
                w.as_any()
                    .downcast_ref::<eui::TabView>()
                    .unwrap()
                    .active_key()
                    != Some(key)
            })
            .unwrap_or(false);
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(ids.navigation, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::TreeView>()
                    .unwrap()
                    .set_selected_keys(&[key.to_owned()], Some(key));
            });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.pages, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::TabView>()
                    .unwrap()
                    .set_active_key(key);
            });
        if changed {
            // Both pages share one viewport. A long basic form must not leave the
            // shorter entry page scrolled past its first controls after navigation.
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(ids.scroll, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::widgets::ScrollView>()
                        .unwrap()
                        .set_scroll_offset(Vec2::ZERO);
                });
        }
        text(
            &mut self.declarative,
            ids.heading,
            if key == "basic" {
                "基本信息"
            } else {
                "项目入口"
            },
        );
        text(
            &mut self.declarative,
            ids.subheading,
            if key == "basic" {
                "用于项目识别与展示，可随时修改。"
            } else {
                "设置点击“运行项目”时首先打开的资源。"
            },
        );
    }
    pub(super) fn hide_settings_confirmation(&mut self) {
        self.project_settings.confirmation = None;
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_settings_modal,
            |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Modal>()
                    .unwrap()
                    .set_visible(false);
            },
        );
    }
    pub(super) fn show_settings_confirmation(&mut self, intent: ConfirmIntent) {
        let Ok(mut template) = CONFIRM.with(|p| {
            p.instantiate(
                &eui::WidgetFactoryRegistry::new(),
                &self.declarative.theme(),
            )
        }) else {
            return;
        };
        let title = template.id("settings-confirm-title").unwrap();
        let message = template.id("settings-confirm-message").unwrap();
        let ids = ConfirmIds {
            save: template.id("settings-confirm-save").unwrap(),
            discard: template.id("settings-confirm-discard").unwrap(),
            cancel: template.id("settings-confirm-cancel").unwrap(),
        };
        let discard_visible = template.id("settings-confirm-discard-visible").unwrap();
        let root = template.take_root();
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_settings_modal,
            |w| {
                let modal = w.as_any_mut().downcast_mut::<eui::Modal>().unwrap();
                modal.set_content(root);
                modal.set_visible(true);
            },
        );
        let (heading, description, button) = match intent {
            ConfirmIntent::Reload => (
                "重新载入项目设置",
                "重新载入会放弃此页未保存的输入，其他文档的编辑不受影响。",
                "重新载入",
            ),
            _ => (
                "项目设置尚未保存",
                "保存更改后继续，或放弃本次设置输入。",
                "保存并继续",
            ),
        };
        text(&mut self.declarative, title, heading);
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(message, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Typography>()
                    .unwrap()
                    .set_text(description);
            });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.save, |w| {
                w.as_any_mut()
                    .downcast_mut::<Button>()
                    .unwrap()
                    .set_label(button);
            });
        if matches!(intent, ConfirmIntent::Reload) {
            visible(&mut self.declarative, discard_visible, false);
        } else {
            let can_save = self.settings_fields_editable()
                && !self.project_settings.stale
                && self
                    .project_settings
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.validate().is_ok());
            enabled(&mut self.declarative, ids.save, can_save);
        }
        self.project_settings.confirmation = Some((intent, ids, template));
    }
}
