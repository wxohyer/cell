//! 仅本进程的静态UI规则身份；不是CAS存在、权限或持久验证标记。
//! 当前闭集不读取Adapter font cache、外部字体、运行主题或可变注册表。
use super::*;
use crate::layout_document::{LayoutBudget, LayoutDocument};
use std::{any::TypeId, mem::size_of};

struct FixedSimpleOpeningRulesV1;
struct FixedDefaultThemeRecipeV1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RuleKey {
    rules: TypeId,
    registry_type: TypeId,
    registry_recipe: usize,
    theme_type: TypeId,
    theme_recipe: usize,
    theme_rules: TypeId,
    features: u16,
    codec: cell_project::ProjectDomainPersistenceDescriptor,
    budget: LayoutBudget,
}
impl RuleKey {
    pub(crate) fn budget(self) -> LayoutBudget {
        self.budget
    }
    pub(crate) fn schema(self) -> &'static str {
        self.codec.working_schema
    }
    #[cfg(test)]
    pub(super) fn altered(self, kind: u8) -> Self {
        struct OtherRules;
        let mut changed = self;
        match kind {
            0 => changed.codec.canonical_version += 1,
            1 => changed.codec.working_schema = "qa.other.schema",
            2 => changed.budget.max_nodes -= 1,
            3 => changed.rules = TypeId::of::<OtherRules>(),
            4 => changed.registry_recipe ^= 1,
            5 => changed.theme_recipe ^= 1,
            _ => changed.features ^= 1,
        }
        changed
    }
}

pub(super) fn current_rules(adapter: &UiProjectAdapter) -> Option<RuleKey> {
    // 新增实例配置必须显式重新审核闭集，而不能默默沿用旧pure-rule声明。
    let UiProjectAdapter {
        font_cache: _,
        environment: _,
        ready_environment: _,
        seed_open: _,
        #[cfg(test)]
            transition_reuse_for_test: _,
        #[cfg(test)]
            frozen_save_reuse_for_test: _,
        #[cfg(test)]
            checkpoint_save_reuse_for_test: _,
        #[cfg(test)]
            saved_image_reuse_for_test: _,
        #[cfg(test)]
            body_limit_for_test: _,
    } = adapter;
    let features = [
        cfg!(feature = "border-beam"),
        cfg!(feature = "color-picker"),
        cfg!(feature = "date-picker"),
        cfg!(feature = "time-picker"),
        cfg!(feature = "math-formula"),
        cfg!(feature = "inspector"),
        cfg!(feature = "floating-window"),
        cfg!(feature = "retainer"),
        cfg!(feature = "descriptions"),
    ]
    .iter()
    .enumerate()
    .fold(0u16, |mask, (bit, enabled)| {
        mask | (u16::from(*enabled) << bit)
    });
    // crate类型/函数身份绑定本进程实际编译的recipe与依赖feature集合；UI显式
    // feature也记录。函数多地址只会失配回A，不把可变运行Theme当固定上下文。
    Some(RuleKey {
        rules: TypeId::of::<FixedSimpleOpeningRulesV1>(),
        registry_type: TypeId::of::<eui::WidgetFactoryRegistry>(),
        registry_recipe: cell_ui_eui::author_registry as fn() -> eui::WidgetFactoryRegistry
            as usize,
        theme_type: TypeId::of::<eui::Theme>(),
        theme_recipe: <eui::Theme as Default>::default as fn() -> eui::Theme as usize,
        theme_rules: TypeId::of::<FixedDefaultThemeRecipeV1>(),
        features,
        codec: adapter.persistence_descriptor()?,
        budget: LayoutBudget::default(),
    })
}

pub(super) fn eligible(
    document: &LayoutDocument,
    registry: &eui::WidgetFactoryRegistry,
    refs: &[cell_project::ProjectDomainAssetReference],
) -> bool {
    refs.is_empty()
        && document.stylesheet.is_empty()
        && document.attachment.is_none()
        && document.public_slots.is_empty()
        && document.plot_curves.is_empty()
        && document.nodes.values().all(|node| {
            node.visible
                && node.attributes.is_empty()
                && node.resource_instance.is_none()
                && node.children.iter().all(|link| link.public_slot.is_none())
                && matches!(
                    node.tag.as_str(),
                    "Label" | "OverlayPanel" | "AnchorPanel" | "HBox" | "VBox"
                )
                && registry.is_builtin(&node.tag)
        })
}

pub(super) fn work(
    metrics: cell_project::ProjectDomainPreparationMetrics,
    input: usize,
) -> Option<u64> {
    let original = (input as u64)
        .checked_mul(8)?
        .checked_add(metrics.snapshot_bytes.checked_mul(8)?)?
        .checked_add(metrics.static_schema_bytes.checked_mul(4)?)?
        .checked_add(metrics.style_work_units.checked_mul(8)?)?;
    // 旧work完整保留；当前完整输入hash和定长匹配frame另显式支付。
    original
        .checked_add(input as u64)?
        .checked_add(check_frame_bytes())
}
pub(super) fn old_stage(
    metrics: cell_project::ProjectDomainPreparationMetrics,
    input: usize,
) -> Option<u64> {
    (input as u64)
        .checked_mul(16)?
        .checked_add(metrics.snapshot_bytes.checked_mul(4)?)?
        .checked_add(metrics.static_schema_bytes.checked_mul(4)?)?
        .checked_add(metrics.style_staged_bytes.checked_mul(8)?)
}
pub(super) fn check_frame_bytes() -> u64 {
    // 保守计完整定长匹配frame/返回report；没有Doc/IR/registry/String/Vec分配。
    size_of::<(RuleKey, AssetId, db::BlobId, db::BlobId, usize, usize)>() as u64
        + size_of::<cell_project::ProjectDomainRetainedOpenReport>() as u64
        + 32
}
