use serde::{Deserialize, Serialize};

/// 通用关键帧，保存时间点与值；`T` 可以是任意可插值的类型。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Key<T> {
    pub t: f32, // 秒
    pub v: T,
}

/// 带贝塞尔控制柄的关键帧，记录左右手柄相对偏移。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyBezier<T> {
    pub t: f32,
    pub v: T,
    pub in_handle: (f32, f32), // 局部空间内的 (dx, dy)
    pub out_handle: (f32, f32),
}
