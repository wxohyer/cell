//! 声明式复合组件工厂注册入口与模块组织。

mod helpers;
mod navigation_factories;
mod patches;
mod viewport_factories;
mod workbench_factories;

use eui::{DeclarativeError, WidgetFactoryRegistry};

pub fn register_declarative_factories(
    registry: &mut WidgetFactoryRegistry,
) -> Result<(), DeclarativeError> {
    crate::plot::register_declarative(registry)?;
    crate::inspector::register_row_factory(registry)?;
    viewport_factories::register(registry)?;
    navigation_factories::register(registry)?;
    workbench_factories::register(registry)?;
    patches::register_style_adapters(registry)?;
    Ok(())
}

#[cfg(test)]
mod tests;
