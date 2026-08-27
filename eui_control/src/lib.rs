//! Adapters between Cell Control commands and reusable EUI host policies.

use std::sync::{
    Arc,
    atomic::{AtomicU8, AtomicU32, Ordering},
};

use cell_core::control::{
    ArgumentSpec, CommandOutput, CommandSpec, ControlError, ControlRegistry, ControlValue,
    ValueKind,
};
pub use render::FramePolicy;

const MODE_DIRTY: u8 = 0;
const MODE_FIXED: u8 = 1;
const MODE_MAX: u8 = 2;
const DEFAULT_FIXED_FPS: u32 = 60;
const MAX_FIXED_FPS: u32 = 1_000;

#[derive(Debug)]
struct FrameControlState {
    mode: AtomicU8,
    fixed_fps: AtomicU32,
}

/// Cloneable application-owned state backing the standard `ui.frame` command.
#[derive(Clone, Debug)]
pub struct UiFrameControl {
    state: Arc<FrameControlState>,
}

impl Default for UiFrameControl {
    fn default() -> Self {
        Self::fixed(DEFAULT_FIXED_FPS)
    }
}

impl UiFrameControl {
    pub fn dirty() -> Self {
        Self::from_policy(FramePolicy::Dirty)
    }

    pub fn fixed(frames_per_second: u32) -> Self {
        Self::from_policy(FramePolicy::fixed(normalize_fps(frames_per_second)))
    }

    pub fn max() -> Self {
        Self::from_policy(FramePolicy::Max)
    }

    pub fn from_policy(policy: FramePolicy) -> Self {
        let (mode, fixed_fps) = encode_policy(policy);
        Self {
            state: Arc::new(FrameControlState {
                mode: AtomicU8::new(mode),
                fixed_fps: AtomicU32::new(fixed_fps),
            }),
        }
    }

    pub fn policy(&self) -> FramePolicy {
        match self.state.mode.load(Ordering::Acquire) {
            MODE_FIXED => FramePolicy::fixed(self.state.fixed_fps.load(Ordering::Acquire).max(1)),
            MODE_MAX => FramePolicy::Max,
            _ => FramePolicy::Dirty,
        }
    }

    pub fn status(&self) -> String {
        describe_policy(self.policy())
    }

    /// Registers the standard namespaced frame policy command.
    pub fn register(&self, registry: &mut ControlRegistry) -> Result<(), ControlError> {
        let control = self.clone();
        registry.register_command(
            CommandSpec::new("ui.frame")
                .with_description("设置 EUI 宿主绘制策略：status、fixed <fps>、max 或 dirty")
                .with_argument(ArgumentSpec::variadic("policy", ValueKind::Text)),
            move |invocation| {
                let arguments = invocation
                    .arguments
                    .iter()
                    .map(ControlValue::display_text)
                    .collect::<Vec<_>>();
                control
                    .execute(&arguments)
                    .map(CommandOutput::completed)
                    .map_err(ControlError::InvalidSyntax)
            },
        )
    }

    pub fn execute(&self, arguments: &[String]) -> Result<String, String> {
        match arguments {
            [] => Ok(self.status()),
            [command] if command.eq_ignore_ascii_case("status") => Ok(self.status()),
            [command] if command.eq_ignore_ascii_case("dirty") => {
                self.store(FramePolicy::Dirty);
                Ok(self.status())
            }
            [command] if command.eq_ignore_ascii_case("max") => {
                self.store(FramePolicy::Max);
                Ok(self.status())
            }
            [command, fps] if command.eq_ignore_ascii_case("fixed") => {
                let fps = fps
                    .parse::<u32>()
                    .map_err(|_| format!("`{fps}` 不是有效帧率；范围为 1..={MAX_FIXED_FPS}"))?;
                if !(1..=MAX_FIXED_FPS).contains(&fps) {
                    return Err(format!("固定帧率必须位于 1..={MAX_FIXED_FPS}"));
                }
                self.store(FramePolicy::fixed(fps));
                Ok(self.status())
            }
            _ => Err("用法：ui.frame <status|fixed FPS|max|dirty>".to_owned()),
        }
    }

    fn store(&self, policy: FramePolicy) {
        let (mode, fixed_fps) = encode_policy(policy);
        self.state.fixed_fps.store(fixed_fps, Ordering::Release);
        self.state.mode.store(mode, Ordering::Release);
    }
}

fn normalize_fps(frames_per_second: u32) -> u32 {
    frames_per_second.clamp(1, MAX_FIXED_FPS)
}

fn encode_policy(policy: FramePolicy) -> (u8, u32) {
    match policy {
        FramePolicy::Dirty => (MODE_DIRTY, DEFAULT_FIXED_FPS),
        FramePolicy::Fixed { frames_per_second } => (MODE_FIXED, normalize_fps(frames_per_second)),
        FramePolicy::Max => (MODE_MAX, DEFAULT_FIXED_FPS),
    }
}

fn describe_policy(policy: FramePolicy) -> String {
    match policy {
        FramePolicy::Dirty => "UI FRAME dirty · 仅在输入、失效或动画时绘制".to_owned(),
        FramePolicy::Fixed { frames_per_second } => {
            format!("UI FRAME fixed · {frames_per_second} FPS")
        }
        FramePolicy::Max => "UI FRAME max · 前台最大帧率绘制".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use cell_core::control::{ControlService, Permission, Principal};

    use super::*;

    #[test]
    fn command_switches_all_supported_policies() {
        let control = UiFrameControl::default();
        assert_eq!(control.policy(), FramePolicy::fixed(60));
        control.execute(&["dirty".to_owned()]).unwrap();
        assert_eq!(control.policy(), FramePolicy::Dirty);
        control.execute(&["max".to_owned()]).unwrap();
        assert_eq!(control.policy(), FramePolicy::Max);
        control
            .execute(&["fixed".to_owned(), "144".to_owned()])
            .unwrap();
        assert_eq!(control.policy(), FramePolicy::fixed(144));
    }

    #[test]
    fn invalid_fixed_rate_is_recoverable() {
        let control = UiFrameControl::default();
        assert!(
            control
                .execute(&["fixed".to_owned(), "0".to_owned()])
                .is_err()
        );
        assert!(
            control
                .execute(&["fixed".to_owned(), "fast".to_owned()])
                .is_err()
        );
        assert_eq!(control.policy(), FramePolicy::fixed(60));
    }

    #[test]
    fn registered_command_uses_core_history_and_dispatch() {
        let control = UiFrameControl::default();
        let mut service = ControlService::default();
        control.register(service.registry_mut()).unwrap();
        let response = service.execute_line(
            Principal::local("test", Permission::Admin),
            "local",
            "ui.frame fixed 30",
        );
        assert!(response.error.is_none());
        assert_eq!(control.policy(), FramePolicy::fixed(30));
        assert_eq!(service.history().count(), 1);
    }
}
