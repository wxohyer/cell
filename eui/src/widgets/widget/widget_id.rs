use uuid::Uuid;

/// UI 控件统一使用的标识类型，底层基于 `Uuid` 确保全局唯一性。
pub type WidgetId = Uuid;
