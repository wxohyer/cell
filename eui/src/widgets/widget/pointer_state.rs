use math::Vec2;

/// 单次归一事件的指针位置和按下／释放标志，不拥有全局指针捕获。
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerState {
    pub position: Vec2,
    pub pressed: bool,
    pub released: bool,
}
