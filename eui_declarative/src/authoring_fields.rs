//! Input extents for the actual parsers. A font-family list, a formula body
//! and a typed parent Slot are separate sources, even on the same element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AuthoringFieldSources {
    #[doc(hidden)]
    pub values: u64,
    #[doc(hidden)]
    pub entries: u64,
    #[doc(hidden)]
    pub tokens: u64,
    #[doc(hidden)]
    pub content: u64,
    #[doc(hidden)]
    pub families: u64,
    #[doc(hidden)]
    pub format_precision: u64,
    #[doc(hidden)]
    pub marks: u64,
    #[doc(hidden)]
    pub json: u64,
    #[doc(hidden)]
    pub colors: u64,
    #[doc(hidden)]
    pub gradient: u64,
}
impl AuthoringFieldSources {
    #[doc(hidden)]
    pub fn add_value(
        &mut self,
        key: &str,
        bytes: u64,
        token: bool,
        precision: u64,
    ) -> Option<()> {
        // No native constructor in the approved recipe parses these as
        // content. Metadata and the edge resolver still consume and pay them.
        if matches!(key, "id" | "class" | "row" | "column" | "style") || key.starts_with("slot-") {
            return Some(());
        }
        self.entries = self.entries.checked_add(1)?;
        self.tokens = self.tokens.checked_add(u64::from(token))?;
        let resolved = if token { bytes.max(48) } else { bytes };
        self.values = self.values.checked_add(resolved)?;
        let target = match key {
            "text" => &mut self.content,
            "font-family" => &mut self.families,
            "format" => {
                self.format_precision = self.format_precision.max(precision);
                return Some(());
            }
            "marks" => &mut self.marks,
            "preset-groups" => &mut self.json,
            "presets" => &mut self.colors,
            "color-gradient" => &mut self.gradient,
            _ => return Some(()),
        };
        *target = target.checked_add(resolved)?;
        Some(())
    }
    #[doc(hidden)]
    pub fn plus(self, rhs: Self) -> Option<Self> {
        Some(Self {
            values: self.values.checked_add(rhs.values)?,
            entries: self.entries.checked_add(rhs.entries)?,
            tokens: self.tokens.checked_add(rhs.tokens)?,
            content: self.content.checked_add(rhs.content)?,
            families: self.families.checked_add(rhs.families)?,
            format_precision: self.format_precision.max(rhs.format_precision),
            marks: self.marks.checked_add(rhs.marks)?,
            json: self.json.checked_add(rhs.json)?,
            colors: self.colors.checked_add(rhs.colors)?,
            gradient: self.gradient.checked_add(rhs.gradient)?,
        })
    }
    #[doc(hidden)]
    pub fn times(self, n: u64) -> Option<Self> {
        Some(Self {
            values: self.values.checked_mul(n)?,
            entries: self.entries.checked_mul(n)?,
            tokens: self.tokens.checked_mul(n)?,
            content: self.content.checked_mul(n)?,
            families: self.families.checked_mul(n)?,
            format_precision: if n > 0 { self.format_precision } else { 0 },
            marks: self.marks.checked_mul(n)?,
            json: self.json.checked_mul(n)?,
            colors: self.colors.checked_mul(n)?,
            gradient: self.gradient.checked_mul(n)?,
        })
    }
    #[doc(hidden)]
    pub fn unknown(bytes: u64, entries: u64, formatted: bool) -> Option<Self> {
        Some(Self {
            // Every unknown category separately takes its full bound.
            values: bytes.checked_mul(7)?,
            entries,
            tokens: entries,
            content: bytes,
            families: bytes,
            marks: bytes,
            json: bytes,
            colors: bytes,
            gradient: bytes,
            format_precision: if formatted { u16::MAX as u64 } else { 0 },
        })
    }
}
