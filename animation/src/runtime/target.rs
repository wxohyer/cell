/// 通过 getter/setter 闭包绑定到任意属性，实现与业务对象的解耦。
pub struct AnimTarget<T> {
    /// 获取当前值的回调，可用于读取动画初始状态。
    pub getter: Box<dyn Fn() -> T + Send + Sync>,
    /// 写回属性的回调，Animator 更新时将调用它。
    pub setter: Box<dyn FnMut(T) + Send>,
}

impl<T> AnimTarget<T> {
    pub fn new<G, S>(getter: G, setter: S) -> Self
    where
        G: Fn() -> T + Send + Sync + 'static,
        S: FnMut(T) + Send + 'static,
    {
        Self {
            getter: Box::new(getter),
            setter: Box::new(setter),
        }
    }
}
