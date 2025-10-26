use super::world::World;

/// Executable unit that mutates the [`World`].
pub trait System: Send {
    fn run(&mut self, world: &mut World);
}

impl<F> System for F
where
    F: FnMut(&mut World) + Send + 'static,
{
    fn run(&mut self, world: &mut World) {
        (self)(world);
    }
}

/// Lifecycle stages executed each frame in the order returned by [`SystemStage::ordered`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemStage {
    PreUpdate,
    Update,
    PostUpdate,
    PreRender,
    Render,
    PostRender,
    Cleanup,
}

impl SystemStage {
    pub fn ordered() -> &'static [SystemStage] {
        use SystemStage::*;
        &[
            PreUpdate, Update, PostUpdate, PreRender, Render, PostRender, Cleanup,
        ]
    }
}
