//! Compile-time platform capabilities exposed by the EUI host.
//!
//! These values describe behavior that is implemented by `eui_winit`, not
//! every capability that the operating system could theoretically provide.

/// Platform family selected by the current Rust compilation target.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PlatformKind {
    MacOs,
    Windows,
    Linux,
    Web,
    OtherDesktop,
}

/// Where application commands should be presented to the user.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuPresentation {
    /// macOS global application menu installed by `muda`.
    NativeGlobal,
    /// EUI command center / application-owned menu surface.
    CommandPalette,
}

/// Title-bar composition currently implemented by the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TitleBarPresentation {
    /// EUI content extends behind native controls.
    NativeOverlay,
    /// The platform title bar remains above the EUI content surface.
    System,
    /// The browser owns the outer window; EUI draws only application chrome.
    Browser,
}

/// Auxiliary-window behavior currently implemented by the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuxiliaryWindowSupport {
    Native,
    Unavailable,
}

/// Implemented native accessibility bridge; a semantic snapshot alone is not a bridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessibilitySupport {
    MacOsAx,
    WindowsUia,
    LinuxAtSpi,
    Unavailable,
}

/// Stable capability snapshot used by applications to select platform UX.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlatformCapabilities {
    pub kind: PlatformKind,
    pub menus: MenuPresentation,
    pub title_bar: TitleBarPresentation,
    pub auxiliary_windows: AuxiliaryWindowSupport,
    /// Text clipboard protocol is implemented; availability and permission are
    /// reported per request through ClipboardReport, never inferred from this flag.
    pub text_clipboard: bool,
    pub accessibility: AccessibilitySupport,
}

impl PlatformCapabilities {
    /// Returns capabilities for the current compile target.
    pub const fn current() -> Self {
        Self::for_platform(current_platform())
    }

    /// Returns the implemented capability matrix for a platform family.
    pub const fn for_platform(kind: PlatformKind) -> Self {
        match kind {
            PlatformKind::MacOs => Self {
                kind,
                text_clipboard: true,
                accessibility: AccessibilitySupport::MacOsAx,
                menus: MenuPresentation::NativeGlobal,
                title_bar: TitleBarPresentation::NativeOverlay,
                auxiliary_windows: AuxiliaryWindowSupport::Native,
            },
            PlatformKind::Windows => Self {
                kind,
                text_clipboard: true,
                accessibility: AccessibilitySupport::WindowsUia,
                menus: MenuPresentation::CommandPalette,
                title_bar: TitleBarPresentation::System,
                auxiliary_windows: AuxiliaryWindowSupport::Native,
            },
            PlatformKind::Linux => Self {
                kind,
                text_clipboard: true,
                accessibility: AccessibilitySupport::LinuxAtSpi,
                menus: MenuPresentation::CommandPalette,
                title_bar: TitleBarPresentation::System,
                auxiliary_windows: AuxiliaryWindowSupport::Native,
            },
            PlatformKind::OtherDesktop => Self {
                kind,
                text_clipboard: true,
                accessibility: AccessibilitySupport::Unavailable,
                menus: MenuPresentation::CommandPalette,
                title_bar: TitleBarPresentation::System,
                auxiliary_windows: AuxiliaryWindowSupport::Native,
            },
            PlatformKind::Web => Self {
                kind,
                text_clipboard: true,
                accessibility: AccessibilitySupport::Unavailable,
                menus: MenuPresentation::CommandPalette,
                title_bar: TitleBarPresentation::Browser,
                auxiliary_windows: AuxiliaryWindowSupport::Unavailable,
            },
        }
    }

    pub const fn supports_native_menu(self) -> bool {
        matches!(self.menus, MenuPresentation::NativeGlobal)
    }

    pub const fn supports_title_bar_overlay(self) -> bool {
        matches!(self.title_bar, TitleBarPresentation::NativeOverlay)
    }

    pub const fn supports_auxiliary_windows(self) -> bool {
        matches!(self.auxiliary_windows, AuxiliaryWindowSupport::Native)
    }

    /// Logical inset reserved for native controls inside an overlay title bar.
    pub const fn title_bar_leading_inset(self) -> f32 {
        if self.supports_title_bar_overlay() {
            78.0
        } else {
            0.0
        }
    }
}

const fn current_platform() -> PlatformKind {
    if cfg!(target_arch = "wasm32") {
        PlatformKind::Web
    } else if cfg!(target_os = "macos") {
        PlatformKind::MacOs
    } else if cfg!(target_os = "windows") {
        PlatformKind::Windows
    } else if cfg!(target_os = "linux") {
        PlatformKind::Linux
    } else {
        PlatformKind::OtherDesktop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_uses_native_chrome_menus_and_auxiliary_windows() {
        let capabilities = PlatformCapabilities::for_platform(PlatformKind::MacOs);
        assert!(capabilities.supports_native_menu());
        assert!(capabilities.supports_title_bar_overlay());
        assert!(capabilities.supports_auxiliary_windows());
        assert_eq!(capabilities.title_bar_leading_inset(), 78.0);
    }

    #[test]
    fn windows_keeps_native_windows_but_uses_application_commands() {
        let capabilities = PlatformCapabilities::for_platform(PlatformKind::Windows);
        assert_eq!(capabilities.menus, MenuPresentation::CommandPalette);
        assert_eq!(capabilities.title_bar, TitleBarPresentation::System);
        assert!(capabilities.supports_auxiliary_windows());
        assert_eq!(capabilities.title_bar_leading_inset(), 0.0);
    }

    #[test]
    fn web_uses_browser_chrome_and_rejects_auxiliary_windows() {
        let capabilities = PlatformCapabilities::for_platform(PlatformKind::Web);
        assert_eq!(capabilities.menus, MenuPresentation::CommandPalette);
        assert_eq!(capabilities.title_bar, TitleBarPresentation::Browser);
        assert!(!capabilities.supports_auxiliary_windows());
        assert_eq!(capabilities.title_bar_leading_inset(), 0.0);
    }
}
