/// Logical workbench actions bound to built-in VS Code-compatible shortcuts.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum WorkbenchShortcut {
    TogglePrimarySideBar,
    TogglePanel,
    ToggleSecondarySideBar,
    Escape,
}

/// Platform-neutral key chord used to match workbench shortcuts.
///
/// `primary_modifier` maps to `Cmd` on macOS and `Ctrl` on Windows/Linux.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct WorkbenchKeyChord {
    pub key: char,
    pub primary_modifier: bool,
    pub alt: bool,
    pub shift: bool,
}

impl WorkbenchKeyChord {
    pub const fn new(key: char, primary_modifier: bool, alt: bool, shift: bool) -> Self {
        Self {
            key,
            primary_modifier,
            alt,
            shift,
        }
    }

    pub const fn primary(key: char) -> Self {
        Self::new(key, true, false, false)
    }

    pub const fn primary_alt(key: char) -> Self {
        Self::new(key, true, true, false)
    }

    pub fn matches(self, other: Self) -> bool {
        self.key.eq_ignore_ascii_case(&other.key)
            && self.primary_modifier == other.primary_modifier
            && self.alt == other.alt
            && self.shift == other.shift
    }
}

/// Configurable keymap for built-in workbench layout shortcuts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkbenchKeymap {
    pub enabled: bool,
    pub toggle_primary_side_bar: Option<WorkbenchKeyChord>,
    pub toggle_panel: Option<WorkbenchKeyChord>,
    pub toggle_secondary_side_bar: Option<WorkbenchKeyChord>,
    pub escape_enabled: bool,
}

impl Default for WorkbenchKeymap {
    fn default() -> Self {
        Self {
            enabled: true,
            toggle_primary_side_bar: Some(WorkbenchKeyChord::primary('b')),
            toggle_panel: Some(WorkbenchKeyChord::primary('j')),
            toggle_secondary_side_bar: Some(WorkbenchKeyChord::primary_alt('b')),
            escape_enabled: true,
        }
    }
}

impl WorkbenchKeymap {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            toggle_primary_side_bar: None,
            toggle_panel: None,
            toggle_secondary_side_bar: None,
            escape_enabled: false,
        }
    }

    pub fn match_chord(&self, chord: WorkbenchKeyChord) -> Option<WorkbenchShortcut> {
        if !self.enabled {
            return None;
        }
        if self
            .toggle_secondary_side_bar
            .is_some_and(|binding| binding.matches(chord))
        {
            return Some(WorkbenchShortcut::ToggleSecondarySideBar);
        }
        if self
            .toggle_primary_side_bar
            .is_some_and(|binding| binding.matches(chord))
        {
            return Some(WorkbenchShortcut::TogglePrimarySideBar);
        }
        if self
            .toggle_panel
            .is_some_and(|binding| binding.matches(chord))
        {
            return Some(WorkbenchShortcut::TogglePanel);
        }
        None
    }
}
