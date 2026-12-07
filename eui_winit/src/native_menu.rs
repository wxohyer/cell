//! Native desktop application menu lifecycle and macOS menu bar integration.

#[cfg(not(target_arch = "wasm32"))]
use winit::event_loop::EventLoop;

#[cfg(not(target_arch = "wasm32"))]
use crate::app::HostUserEvent;
#[cfg(target_os = "macos")]
use crate::app::{NativeMenuGroup, NativeMenuItem};

/// Only the application's primary window or the whole loop retires its menu.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug)]
pub(crate) enum NativeMenuExitEvent {
    WindowDestroyed { primary: bool },
    LoopExiting,
}

/// Drop the existing owner before returning to AppKit's nested menu loop. Muda's
/// native menu references already cancel tracking in Drop; no native pointer is kept.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn retire_native_menu<T>(menu: &mut Option<T>, retired: &mut bool, event: NativeMenuExitEvent) {
    log::debug!(target: "cell_host_trace",
        "native_menu_exit event={event:?} phase=received retired={} has_menu={}",
        *retired, menu.is_some());
    if matches!(
        event,
        NativeMenuExitEvent::WindowDestroyed { primary: false }
    ) {
        return;
    }
    // Close installation before Drop, including any native callbacks it queues.
    *retired = true;
    log::debug!(target: "cell_host_trace",
        "native_menu_exit event={event:?} phase=before_take has_menu={}", menu.is_some());
    let taken = menu.take();
    let had_menu = taken.is_some();
    log::debug!(target: "cell_host_trace",
        "native_menu_exit event={event:?} phase=owner_taken had_menu={had_menu}");
    drop(taken);
    log::debug!(target: "cell_host_trace",
        "native_menu_exit event={event:?} phase=owner_dropped had_menu={had_menu}");
}

/// Both Resumed installation and AboutToWait refresh obey the same irreversible gate.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn with_live_native_menu(retired: bool, update: impl FnOnce()) {
    if !retired {
        update();
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn install_native_menu_event_handler(event_loop: &EventLoop<HostUserEvent>) {
    #[cfg(target_os = "macos")]
    {
        let proxy = event_loop.create_proxy();
        muda::MenuEvent::set_event_handler(Some(move |event: muda::MenuEvent| {
            let _ = proxy.send_event(HostUserEvent::NativeMenu(event.id.0));
        }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = event_loop;
}

#[cfg(target_os = "macos")]
pub(crate) fn install_macos_menu(
    app_name: &str,
    groups: &[NativeMenuGroup],
) -> anyhow::Result<muda::Menu> {
    use muda::{Menu, MenuItem, PredefinedMenuItem, Submenu};

    let menu = Menu::new();
    let application = Submenu::new(app_name, true);
    application.append(&PredefinedMenuItem::about(None, None))?;
    application.append(&PredefinedMenuItem::separator())?;
    application.append(&PredefinedMenuItem::services(None))?;
    application.append(&PredefinedMenuItem::separator())?;
    application.append(&PredefinedMenuItem::hide(None))?;
    application.append(&PredefinedMenuItem::hide_others(None))?;
    application.append(&PredefinedMenuItem::show_all(None))?;
    application.append(&PredefinedMenuItem::separator())?;
    application.append(&MenuItem::with_id(
        "cell.host.quit",
        "退出",
        true,
        Some("CmdOrCtrl+Q".parse()?),
    ))?;
    menu.append(&application)?;

    for group in groups {
        let submenu = Submenu::new(&group.title, true);
        append_native_items(&submenu, &group.items)?;
        menu.append(&submenu)?;
    }
    fn append_native_items(parent: &Submenu, items: &[NativeMenuItem]) -> anyhow::Result<()> {
        for item in items {
            if let Some(children) = &item.children {
                let submenu = Submenu::new(&item.title, item.enabled);
                append_native_items(&submenu, children)?;
                parent.append(&submenu)?;
            } else {
                let accelerator = item.accelerator.as_deref().map(str::parse).transpose()?;
                parent.append(&MenuItem::with_id(
                    &item.command,
                    &item.title,
                    item.enabled,
                    accelerator,
                ))?;
            }
        }
        Ok(())
    }
    menu.init_for_nsapp();
    Ok(menu)
}
