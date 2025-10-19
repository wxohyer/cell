use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimationEvent {
    /// 事件名称，可用于上层逻辑的模式匹配。
    pub name: String,
    /// 附带的 JSON 数据，方便传输自定义载荷。
    pub payload: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Marker(pub f32); // 关键帧标记，记录秒级时间点
