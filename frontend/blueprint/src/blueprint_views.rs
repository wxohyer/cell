//! 蓝图视图控制器门面：定义 BlueprintViews 句柄并拆分调试同步、检查器、交互回执与画布导航子模块。

//! 蓝图视图协调器（BlueprintViews）：连接宿主状态、属性检查器、导航与画布 Widget。
use super::*;

#[derive(Clone, Default)]
pub struct BlueprintViews {
    pub(super) state: Rc<RefCell<State>>,
}

impl BlueprintViews {
    /// 更新当前视图的 Pin 绘制参数。
    pub fn set_pin_effects_tuning(&self, tuning: PinEffectsTuning) {
        let mut state = self.state.borrow_mut();
        if state.pin_effects.tuning != tuning {
            state.pin_effects.tuning = tuning;
            state.pin_effects.epoch = state.pin_effects.epoch.wrapping_add(1);
        }
    }

    /// 在当前投影中固定一条连线预览，供宿主进行可重复的视觉比较。
    pub fn set_pin_effects_preview(&self, preview: Option<PinEffectsPreview>) {
        let mut state = self.state.borrow_mut();
        let preview = preview.and_then(|preview| {
            let document = state.author.document.as_ref()?;
            (preview.source_node != preview.target_node
                && preview.offset.x.is_finite()
                && preview.offset.y.is_finite()
                && document
                    .node(preview.source_node)?
                    .pin(preview.source_pin)
                    .is_some()
                && document
                    .node(preview.target_node)?
                    .pin(preview.target_pin)
                    .is_some())
            .then(|| (Arc::downgrade(document), preview))
        });
        let unchanged = match (&state.pin_effects.preview, &preview) {
            (Some((current_document, current)), Some((document, preview))) => {
                current_document.ptr_eq(document) && current == preview
            }
            (None, None) => true,
            _ => false,
        };
        if !unchanged {
            state.pin_effects.preview = preview;
            state.pin_effects.epoch = state.pin_effects.epoch.wrapping_add(1);
        }
    }

    /// 允许只读画布捕获仅用于展示的 Pin 拖动。
    pub fn set_pin_effects_manual_preview(&self, enabled: bool) {
        let mut state = self.state.borrow_mut();
        if state.pin_effects.manual != enabled {
            state.pin_effects.manual = enabled;
            state.pin_effects.epoch = state.pin_effects.epoch.wrapping_add(1);
        }
    }
}

#[path = "blueprint_views/debug_and_sync.rs"]
mod debug_and_sync;
#[path = "blueprint_views/inspector.rs"]
mod inspector;
pub(super) use inspector::input_device_icon;
#[path = "blueprint_views/interaction_and_receipts.rs"]
mod interaction_and_receipts;
#[path = "blueprint_views/navigation_and_actions.rs"]
mod navigation_and_actions;
