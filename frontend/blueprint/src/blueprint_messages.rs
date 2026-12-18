//! 蓝图运行消息浮层：基于 `eui_components::ScopedMessageHost` 绑定 `blueprint::RunId` 作用域。

pub type BlueprintMessages = eui_components::ScopedMessageHost<blueprint::RunId>;

/// 在声明式工厂中注册蓝图画布消息浮层标签。
pub fn register(registry: &mut eui::WidgetFactoryRegistry) -> Result<(), eui::DeclarativeError> {
    BlueprintMessages::register_screen_tag(registry, "BlueprintMessages")
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    #[test]
    fn runtime_scope_replacement_and_stop_clear_previous_screen_messages() {
        let first = cell_id::SystemIdGenerator.generate::<blueprint::RunId>();
        let second = cell_id::SystemIdGenerator.generate::<blueprint::RunId>();
        let mut view = BlueprintMessages::new_screen();
        view.set_runtime_scope(Some(first));
        view.message.info("first");
        view.set_runtime_scope(Some(first));
        assert_eq!(view.message.items().len(), 1);
        view.set_runtime_scope(Some(second));
        assert!(view.message.is_empty());
        view.message.info("second");
        view.set_runtime_scope(None);
        assert!(view.message.is_empty());
    }
}
