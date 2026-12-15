//! 共用语义输入词汇与配置驱动的事件期断开解释，生产和测试使用同一路径。
pub use editor_ui_shared::input_intent::*;

/// 只读节点上下文动作的设备绑定；视图只消费意图。
pub fn context_request_position(pointer: &PointerIntent) -> Option<math::Vec2> {
    (pointer.phase == PointerPhase::Begin && pointer.button == eui::PointerButton::Secondary)
        .then_some(pointer.position)
}

/// 在按下时冻结节点操作，后续修饰键变化不改变已经开始的拖动。
pub(crate) fn duplicate_drag_requested(pointer: &PointerIntent) -> bool {
    pointer.phase == PointerPhase::Begin
        && pointer.button == eui::PointerButton::Primary
        && pointer.modifiers.alt
        && selection_intent(pointer) == SelectionIntent::Replace
}

pub(crate) fn force_marquee_requested(pointer: &PointerIntent) -> bool {
    pointer.phase == PointerPhase::Begin
        && pointer.button == eui::PointerButton::Primary
        && pointer.modifiers.shift
        && (pointer.modifiers.control || pointer.modifiers.command)
        && !pointer.modifiers.alt
}

pub fn disconnect_requested(
    configured: bool,
    mask: Option<eui::UiModifiers>,
    pointer: &PointerIntent,
    managed: bool,
) -> bool {
    if let Some(mask) = mask {
        (mask.alt && pointer.modifiers.alt)
            || (mask.control && pointer.modifiers.control)
            || (mask.shift && pointer.modifiers.shift)
            || (mask.command && pointer.modifiers.command)
    } else {
        configured && !managed
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinEffectsDragMode {
    Manual,
    Placement,
}

pub(crate) enum PinEffectsDragIntent {
    Begin {
        position: math::Vec2,
        mode: PinEffectsDragMode,
    },
    Follow(math::Vec2),
    Finish(Option<math::Vec2>),
    Cancel,
    Consume,
}

/// 将调参画布的指针和 Command 组合解释为预览线端点操作。
pub(crate) fn pin_effects_drag(
    event: &eui::UiEvent,
    pointer: Option<&PointerIntent>,
    active: Option<PinEffectsDragMode>,
) -> Option<PinEffectsDragIntent> {
    use PinEffectsDragIntent::*;

    let placing = active == Some(PinEffectsDragMode::Placement);
    if placing && matches!(event.kind, eui::UiEventKind::Modifiers(mods) if !mods.command) {
        return Some(Finish(None));
    }
    let pointer = pointer?;
    if active.is_none() {
        return (pointer.phase == PointerPhase::Begin
            && pointer.button == eui::PointerButton::Primary)
            .then_some(Begin {
                position: pointer.position,
                mode: if pointer.modifiers.command {
                    PinEffectsDragMode::Placement
                } else {
                    PinEffectsDragMode::Manual
                },
            });
    }
    Some(match pointer.phase {
        PointerPhase::Update if placing && !pointer.modifiers.command => Finish(None),
        PointerPhase::Update => Follow(pointer.position),
        PointerPhase::End if pointer.button == eui::PointerButton::Primary => {
            Finish((!placing || pointer.modifiers.command).then_some(pointer.position))
        }
        PointerPhase::Cancel => Cancel,
        PointerPhase::Leave if !placing => Cancel,
        _ => Consume,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_or_control_requests_disconnect_but_command_does_not() {
        let mut pointer = PointerIntent {
            phase: PointerPhase::Begin,
            button: eui::PointerButton::Primary,
            position: math::Vec2::ZERO,
            pressed: true,
            modifiers: Default::default(),
        };
        assert!(!disconnect_requested(
            false,
            Some(eui::UiModifiers {
                alt: true,
                control: true,
                ..Default::default()
            }),
            &pointer,
            true
        ));
        pointer.modifiers.alt = true;
        assert!(disconnect_requested(
            false,
            Some(eui::UiModifiers {
                alt: true,
                control: true,
                ..Default::default()
            }),
            &pointer,
            true
        ));
        pointer.modifiers.alt = false;
        pointer.modifiers.control = true;
        assert!(disconnect_requested(
            false,
            Some(eui::UiModifiers {
                alt: true,
                control: true,
                ..Default::default()
            }),
            &pointer,
            true
        ));
        pointer.modifiers.control = false;
        pointer.modifiers.command = true;
        assert!(!disconnect_requested(
            false,
            Some(eui::UiModifiers {
                alt: true,
                control: true,
                ..Default::default()
            }),
            &pointer,
            true
        ));
    }
    #[test]
    fn disconnect_uses_event_snapshot_and_configuration_instead_of_frame_end_state() {
        let mask = Some(eui::UiModifiers {
            alt: true,
            ..Default::default()
        });
        let mut pointer = PointerIntent {
            phase: PointerPhase::Begin,
            button: eui::PointerButton::Primary,
            position: math::Vec2::ZERO,
            pressed: true,
            modifiers: Default::default(),
        };
        // 先click再press，以及release后普通click：即便最终动作active也不重解释旧click。
        assert!(!disconnect_requested(true, mask, &pointer, true));
        assert!(!disconnect_requested(false, mask, &pointer, true));
        pointer.modifiers.alt = true;
        // press→click→release同帧，最终active为false，但此click的真实配置语义为断开。
        assert!(disconnect_requested(false, mask, &pointer, true));
        // 配置禁用/缺失时没有硬编码Alt旁路。
        assert!(!disconnect_requested(false, None, &pointer, true));
        assert!(!disconnect_requested(true, None, &pointer, true));
        assert!(disconnect_requested(true, None, &pointer, false));
        let shift = Some(eui::UiModifiers {
            shift: true,
            ..Default::default()
        });
        assert!(!disconnect_requested(true, shift, &pointer, true));
        pointer.modifiers.shift = true;
        assert!(disconnect_requested(false, shift, &pointer, true));
    }
}
