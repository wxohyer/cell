//! 独立的实时烟火编辑器表单，与粒子编辑器完全解耦。
use crate::effect_author_inspector::{
    EffectApplyRequest, EffectAuthorDecision, EffectAuthorFrame, EffectAuthorVersion,
    EffectSubmissionResult, EffectViewLease,
};
use cell_3d::{
    asset::{AssetData, AssetDocument},
    effects::EffectAsset,
};
use eui::{
    BoundedSemanticsWidget, DeclarativeUi, UiAction, UiActionKind, UiActionValue, Widget, WidgetId,
    WidgetRef,
};

const FIRE_FIELDS: [(&str, f64, f64, f64); 2] =
    [("浮力", 0., 20., 0.05), ("火焰亮度", 0., 20., 0.05)];

struct Baseline {
    version: EffectAuthorVersion,
    lease: EffectViewLease,
    hash: db::BlobId,
    definition: EffectAsset,
}

/// 独立的实时烟火参数表单（横向拖动实时预览，松手提交单次命令）。
pub struct FireInspector {
    status: WidgetId,
    fire_numbers: [WidgetId; 2],
    retry: WidgetId,
    verify: WidgetId,
    baseline: Option<Baseline>,
    draft: Option<EffectAsset>,
    writable: bool,
    pending: bool,
    submitted: bool,
    unknown: bool,
    dirty: bool,
    message: Option<String>,
    source_error: Option<String>,
    preview_generation: u64,
    preview_authorized: bool,
    editing: Option<(WidgetId, EffectAuthorVersion, EffectViewLease)>,
}

impl FireInspector {
    pub fn new() -> (WidgetRef, Self) {
        let mut root = eui::VBox::new();
        root.set_padding(math::Vec2::splat(12.));
        root.set_spacing(7.);
        let status = root.push(eui::Label::new("正在读取实时烟火状态…"));
        root.push(eui::Label::new("实时烟火参数（独立编辑器）"));
        let fire_numbers = FIRE_FIELDS.map(|(label, min, max, step)| {
            let mut label = eui::Label::new(label);
            let mut input = eui::InputNumber::new();
            input.set_bounds(Some(min), Some(max));
            input.set_step(step);
            input.set_format("#.##");
            input.set_drag_to_adjust(true);
            input.set_field_label(label.field_label());
            let id = input.id();
            let mut row = eui::HBox::new();
            row.set_spacing(8.);
            let mut caption = eui::SizeBox::new();
            caption.set_width(Some(94.));
            caption.set_child(Box::new(label));
            row.push(caption);
            row.push(input);
            root.push(row);
            id
        });
        let retry = root.push(eui::Button::new("重读烟火参数"));
        let verify = root.push(eui::Button::new("核实写入结果"));
        let mut scroll = eui::widgets::ScrollView::with_content(Box::new(root));
        scroll.set_allow_horizontal_scroll(false);
        (
            Box::new(scroll),
            Self {
                status,
                fire_numbers,
                retry,
                verify,
                baseline: None,
                draft: None,
                writable: false,
                pending: false,
                submitted: false,
                unknown: false,
                dirty: false,
                message: None,
                source_error: None,
                preview_generation: 0,
                preview_authorized: false,
                editing: None,
            },
        )
    }

    pub fn retire(&mut self, ui: &mut DeclarativeUi) {
        self.preview_authorized = false;
        self.baseline = None;
        self.draft = None;
        self.dirty = false;
        self.submitted = false;
        self.writable = false;
        self.message = None;
        self.retire_inputs(ui);
        self.refresh(ui);
    }

    pub fn report_error(&mut self, ui: &mut DeclarativeUi, message: String) {
        self.message = Some(message);
        self.refresh(ui);
    }

    pub fn cancel_unconfirmed_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        if self.submitted || self.pending || self.unknown || !self.has_unconfirmed_draft() {
            return false;
        }
        self.cancel_draft(ui);
        self.refresh(ui);
        true
    }

    fn cancel_draft(&mut self, ui: &mut DeclarativeUi) {
        self.retire_inputs(ui);
        self.draft = self.baseline.as_ref().map(|b| b.definition.clone());
        self.dirty = false;
        self.message = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
    }

    fn retire_inputs(&mut self, ui: &mut DeclarativeUi) {
        self.editing = None;
        for id in self.fire_numbers {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap()
                        .cancel_edit()
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
    }

    pub fn sync(&mut self, ui: &mut DeclarativeUi, frame: Option<EffectAuthorFrame<'_>>) {
        let Some(frame) = frame else {
            self.preview_authorized = false;
            self.writable = false;
            self.refresh(ui);
            return;
        };
        if !frame.writable && !frame.pending && !frame.unknown && self.dirty {
            self.cancel_draft(ui);
        }
        self.unknown = frame.unknown;
        self.writable = frame.writable;
        self.pending = frame.pending;
        self.source_error = frame.error.map(str::to_owned);
        self.preview_authorized = frame.author.is_some() && frame.error.is_none();
        if let Some(author) = frame.author {
            let version = EffectAuthorVersion {
                project: frame.project,
                asset: frame.asset,
                project_revision: frame.project_revision,
                author_revision: author.document.revision,
            };
            if self
                .baseline
                .as_ref()
                .is_none_or(|b| b.version != version || b.lease != frame.lease)
            {
                self.retire_inputs(ui);
                match AssetDocument::decode(&author.document.bytes).map(|d| d.data) {
                    Ok(AssetData::Effect(definition)) if definition.fire.is_some() => {
                        self.draft = Some(definition.clone());
                        self.baseline = Some(Baseline {
                            version,
                            lease: frame.lease,
                            hash: db::BlobId::for_bytes(&author.document.bytes),
                            definition,
                        });
                        self.preview_generation = self.preview_generation.wrapping_add(1);
                        self.dirty = false;
                        self.submitted = false;
                        self.unknown = frame.unknown;
                        self.message = None;
                    }
                    Ok(_) => {
                        self.baseline = None;
                        self.draft = None;
                    }
                    Err(error) => {
                        self.baseline = None;
                        self.draft = None;
                        self.source_error = Some(error.to_string());
                    }
                }
            }
        } else {
            self.writable = false;
        }
        self.refresh(ui);
    }

    pub fn complete(
        &mut self,
        ui: &mut DeclarativeUi,
        version: EffectAuthorVersion,
        lease: EffectViewLease,
        result: EffectSubmissionResult,
    ) {
        if self
            .baseline
            .as_ref()
            .is_none_or(|b| b.version != version || b.lease != lease)
        {
            return;
        }
        match result {
            EffectSubmissionResult::Applied => {
                self.submitted = true;
                self.message = Some("已确认；等待新作者状态，保存将发布项目".into());
            }
            EffectSubmissionResult::NoChange => {
                self.submitted = false;
                self.dirty = false;
                self.message = Some("参数没有变化".into());
            }
            EffectSubmissionResult::Rejected(error) => {
                self.submitted = false;
                self.cancel_draft(ui);
                self.message = Some(error);
            }
            EffectSubmissionResult::Unknown(error) => {
                self.submitted = true;
                self.unknown = true;
                self.message = Some(format!("结果尚未确定，保留原命令，未重试：{error}"));
            }
        }
        self.refresh(ui);
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<EffectAuthorDecision> {
        let fire_field = self.fire_numbers.iter().position(|id| *id == action.source);
        if fire_field.is_none() && ![self.retry, self.verify].contains(&action.source) {
            return None;
        }
        if action.kind == UiActionKind::Activated && !self.pending {
            if action.source == self.retry && !self.unknown {
                return Some(EffectAuthorDecision::Retry);
            }
            if action.source == self.verify && self.unknown {
                return Some(EffectAuthorDecision::Verify);
            }
        }
        if action.kind == UiActionKind::EditCancelled && !self.submitted {
            self.cancel_draft(ui);
            self.refresh(ui);
            return Some(EffectAuthorDecision::Updated);
        }
        if !self.writable || self.pending || self.submitted || self.unknown {
            return Some(EffectAuthorDecision::Updated);
        }
        let index = fire_field?;
        let baseline = self.baseline.as_ref()?;
        let key = (action.source, baseline.version, baseline.lease);
        if action.kind == UiActionKind::EditStarted {
            self.editing = Some(key);
        } else if self.editing == Some(key)
            && matches!(
                action.kind,
                UiActionKind::ValueChanged
                    | UiActionKind::Incremented
                    | UiActionKind::Decremented
                    | UiActionKind::EditConfirmed
            )
            && let UiActionValue::Number(value) = action.value
        {
            let (_, min, max, _) = FIRE_FIELDS[index];
            if !(min..=max).contains(&value) {
                return Some(EffectAuthorDecision::Updated);
            }
            let definition = self.draft.as_mut()?;
            let fire = definition.fire.as_mut()?;
            let field = if index == 0 {
                &mut fire.buoyancy
            } else {
                &mut fire.flame_brightness
            };
            let value = value as f32;
            if *field != value {
                *field = value;
                self.dirty = definition != &baseline.definition;
                self.preview_generation = self.preview_generation.wrapping_add(1);
                self.message = None;
            }
            if action.kind == UiActionKind::EditConfirmed {
                self.editing = None;
                if self.dirty {
                    let request = EffectApplyRequest {
                        version: baseline.version,
                        lease: baseline.lease,
                        original_hash: baseline.hash,
                        definition: definition.clone(),
                    };
                    self.submitted = true;
                    self.message = Some("正在确认烟火参数…".into());
                    self.refresh(ui);
                    return Some(EffectAuthorDecision::Apply(Box::new(request)));
                }
            }
        }
        self.refresh(ui);
        Some(EffectAuthorDecision::Updated)
    }

    pub fn has_unconfirmed_draft(&self) -> bool {
        !self.submitted && (self.dirty || self.editing.is_some())
    }

    pub fn preview_candidate(&self) -> Option<(EffectAuthorVersion, u64, &EffectAsset)> {
        if !self.preview_authorized || self.unknown {
            return None;
        }
        Some((
            self.baseline.as_ref()?.version,
            self.preview_generation,
            self.draft.as_ref()?,
        ))
    }

    fn refresh(&self, ui: &mut DeclarativeUi) {
        let scene = ui.runtime_mut().scene_mut();
        let enabled = self.writable && !self.pending && !self.submitted && !self.unknown;
        if let Some(fire) = self.draft.as_ref().and_then(|d| d.fire.as_ref()) {
            for (id, value) in self
                .fire_numbers
                .into_iter()
                .zip([f64::from(fire.buoyancy), f64::from(fire.flame_brightness)])
            {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                    if !input.has_unconfirmed_edit() {
                        input.set_value(value);
                    }
                    input.set_enabled(enabled);
                });
            }
        }
        scene.with_widget_mut_preserving_structure(self.retry, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(!self.pending && !self.unknown)
        });
        scene.with_widget_mut_preserving_structure(self.verify, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(!self.pending && self.unknown)
        });
        let message = self
            .message
            .as_deref()
            .or(self.source_error.as_deref())
            .unwrap_or(if self.baseline.is_none() {
                "正在读取实时烟火参数…"
            } else if self.dirty {
                "实时烟火草稿预览中"
            } else {
                "横向拖动实时预览，松手确认"
            });
        scene.with_widget_mut_preserving_structure(self.status, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Label>()
                .unwrap()
                .set_text(message)
        });
    }
}
