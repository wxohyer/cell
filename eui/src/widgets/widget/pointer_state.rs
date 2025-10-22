use math::Vec2;

/// 指针状态，用于描述鼠标（或手指）与控件的关系。
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerState {
    pub position: Vec2,
    pub pressed: bool,
    pub released: bool,
}
