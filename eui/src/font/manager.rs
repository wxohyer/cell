//! Font registration, family matching, and fallback resolution.

use std::{
    collections::HashSet,
    sync::{Arc, OnceLock},
};

use fontdue::{Font, FontSettings};

use super::{FontId, FontLoadError};

const BUILTIN_FAMILY: &str = "Cell SimSun Fallback";
const BUILTIN_FONT: &[u8] = include_bytes!("../../assets/fonts/simsun.ttf");
const UI_FAMILY: &str = "Cell Inter";
const UI_REGULAR_FONT: &[u8] = include_bytes!("../../assets/fonts/inter/Inter-Regular.ttf");
const UI_SEMIBOLD_FONT: &[u8] = include_bytes!("../../assets/fonts/inter/Inter-SemiBold.ttf");
const MONOSPACE_FAMILY: &str = "Cell JetBrains Mono";
const MONOSPACE_REGULAR_FONT: &[u8] =
    include_bytes!("../../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf");
const MONOSPACE_SEMIBOLD_FONT: &[u8] =
    include_bytes!("../../assets/fonts/jetbrains-mono/JetBrainsMono-SemiBold.ttf");

/// Origin of a registered font face. Resolution uses this order when multiple
/// faces expose the same family name.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FontSourceKind {
    Application,
    System,
    BuiltIn,
}

/// Generic and named family selectors accepted by styles and font requests.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum FontFamily {
    Named(String),
    SystemUi,
    SansSerif,
    Monospace,
}

impl FontFamily {
    pub fn named(name: impl Into<String>) -> Self {
        Self::Named(name.into())
    }
}

/// Ordered CSS-like family list.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FontFamilyList(Vec<FontFamily>);

impl FontFamilyList {
    pub fn new(families: impl IntoIterator<Item = FontFamily>) -> Self {
        Self(families.into_iter().collect())
    }

    pub fn system_ui() -> Self {
        Self(vec![FontFamily::SystemUi, FontFamily::SansSerif])
    }

    pub fn monospace() -> Self {
        Self(vec![FontFamily::Monospace])
    }

    pub fn families(&self) -> &[FontFamily] {
        &self.0
    }

    /// Parses the subset of CSS `font-family` required by EUI. Quoted names,
    /// comma-separated fallbacks, and the generic system families are kept.
    pub fn parse_css(value: &str) -> Result<Self, FontLoadError> {
        let mut families = Vec::new();
        for raw in value.split(',') {
            let name = raw.trim().trim_matches(['\'', '"']);
            if name.is_empty() {
                return Err(FontLoadError::InvalidFamilyList);
            }
            let family = match name.to_ascii_lowercase().as_str() {
                "system-ui" => FontFamily::SystemUi,
                "sans-serif" => FontFamily::SansSerif,
                "monospace" => FontFamily::Monospace,
                _ => FontFamily::Named(name.to_owned()),
            };
            families.push(family);
        }
        if families.is_empty() {
            return Err(FontLoadError::InvalidFamilyList);
        }
        Ok(Self(families))
    }
}

/// Semantic typography roles consumed by widgets and themes.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum FontRole {
    #[default]
    Ui,
    Body,
    Title,
    Code,
    Monospace,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FontWeight(pub u16);

impl FontWeight {
    pub const REGULAR: Self = Self(400);
    pub const SEMIBOLD: Self = Self(600);
    pub const BOLD: Self = Self(700);
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
}

/// A request used by layout and fallback selection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FontRequest {
    pub role: FontRole,
    pub families: Option<FontFamilyList>,
    pub weight: FontWeight,
    pub style: FontStyle,
}

impl FontRequest {
    pub fn role(role: FontRole) -> Self {
        Self {
            role,
            families: None,
            weight: FontWeight::REGULAR,
            style: FontStyle::Normal,
        }
    }

    pub fn families(families: FontFamilyList) -> Self {
        Self {
            role: FontRole::Ui,
            families: Some(families),
            weight: FontWeight::REGULAR,
            style: FontStyle::Normal,
        }
    }

    pub fn with_weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn with_style(mut self, style: FontStyle) -> Self {
        self.style = style;
        self
    }
}

impl Default for FontRequest {
    fn default() -> Self {
        Self::role(FontRole::Ui)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontResolutionStatus {
    Exact,
    Fallback,
    BuiltInFallback,
    Unresolved,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FontResolution {
    pub font: Option<FontId>,
    pub family: Option<String>,
    pub source: Option<FontSourceKind>,
    pub status: FontResolutionStatus,
}

/// Non-fatal diagnostics produced while discovering platform fonts.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FontRegistrationReport {
    pub registered: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

#[derive(Clone)]
struct FontFace {
    family_names: Vec<String>,
    source: FontSourceKind,
    weight: FontWeight,
    style: FontStyle,
    font: Arc<Font>,
}

/// Registered font faces and their source metadata.
#[derive(Clone, Default)]
pub struct FontDatabase {
    faces: Vec<FontFace>,
}

impl FontDatabase {
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    fn register(
        &mut self,
        family: String,
        source: FontSourceKind,
        data: impl std::ops::Deref<Target = [u8]> + Send + Sync + 'static,
        collection_index: u32,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        let font = Font::from_bytes(
            data,
            FontSettings {
                collection_index,
                ..FontSettings::default()
            },
        )
        .map_err(FontLoadError::Invalid)?;
        self.register_parsed(family, source, Arc::new(font), weight, style)
    }

    fn register_parsed(
        &mut self,
        family: String,
        source: FontSourceKind,
        font: Arc<Font>,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        let index = u16::try_from(self.faces.len()).map_err(|_| FontLoadError::TooManyFonts)?;
        self.faces.push(FontFace {
            family_names: vec![family],
            source,
            weight,
            style,
            font,
        });
        Ok(FontId(index))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn add_alias(&mut self, id: FontId, family: &str) {
        let Some(face) = self.faces.get_mut(id.0 as usize) else {
            return;
        };
        if !face
            .family_names
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(family))
        {
            face.family_names.push(family.to_owned());
        }
    }

    pub(crate) fn font(&self, id: FontId) -> Option<&Font> {
        self.faces.get(id.0 as usize).map(|face| face.font.as_ref())
    }

    pub(crate) fn fonts(&self) -> impl Iterator<Item = &Font> {
        self.faces.iter().map(|face| face.font.as_ref())
    }
}

/// Platform-neutral font service. It owns registered faces and resolves a
/// deterministic fallback chain; platform discovery is a narrow cfg adapter.
#[derive(Clone)]
pub struct FontManager {
    database: FontDatabase,
    system_ui: Vec<FontId>,
    system_fallbacks: Vec<FontId>,
    monospace: Vec<FontId>,
    built_in: Option<FontId>,
    system_fonts_registered: bool,
    defaults: [FontFamilyList; 5],
}

impl FontManager {
    /// Creates a manager with deterministic UI and monospace faces plus Cell's
    /// built-in CJK font as the final fallback. Corrupt bundled faces are
    /// skipped instead of preventing the UI from starting.
    pub fn new() -> Self {
        let mut manager = Self::empty();
        manager.register_bundled_defaults();
        if let Some(font) = builtin_font()
            && let Ok(id) = manager.database.register_parsed(
                BUILTIN_FAMILY.to_owned(),
                FontSourceKind::BuiltIn,
                font,
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
        {
            manager.built_in = Some(id);
        }
        manager
    }

    fn register_bundled_defaults(&mut self) {
        for (bytes, weight) in [
            (UI_REGULAR_FONT, FontWeight::REGULAR),
            (UI_SEMIBOLD_FONT, FontWeight::SEMIBOLD),
        ] {
            if let Ok(id) = self.register_font_variant(UI_FAMILY, bytes, weight, FontStyle::Normal)
            {
                self.push_system_ui(id);
            }
        }

        for (bytes, weight) in [
            (MONOSPACE_REGULAR_FONT, FontWeight::REGULAR),
            (MONOSPACE_SEMIBOLD_FONT, FontWeight::SEMIBOLD),
        ] {
            if let Ok(id) =
                self.register_font_variant(MONOSPACE_FAMILY, bytes, weight, FontStyle::Normal)
            {
                self.push_monospace(id);
            }
        }
    }

    pub fn empty() -> Self {
        Self {
            database: FontDatabase::default(),
            system_ui: Vec::new(),
            system_fallbacks: Vec::new(),
            monospace: Vec::new(),
            built_in: None,
            system_fonts_registered: false,
            defaults: std::array::from_fn(|index| {
                if index == FontRole::Monospace as usize || index == FontRole::Code as usize {
                    FontFamilyList::monospace()
                } else {
                    FontFamilyList::system_ui()
                }
            }),
        }
    }

    /// Creates the cached platform default used by EUI scenes.
    pub fn platform_default() -> Self {
        static PLATFORM_DEFAULT: OnceLock<FontManager> = OnceLock::new();
        PLATFORM_DEFAULT
            .get_or_init(|| {
                let mut manager = Self::new();
                let _ = manager.register_system_fonts();
                manager
            })
            .clone()
    }

    pub fn database(&self) -> &FontDatabase {
        &self.database
    }

    pub fn register_font(
        &mut self,
        family: impl Into<String>,
        bytes: &[u8],
    ) -> Result<FontId, FontLoadError> {
        self.database.register(
            family.into(),
            FontSourceKind::Application,
            bytes.to_vec(),
            0,
            FontWeight::REGULAR,
            FontStyle::Normal,
        )
    }

    pub fn register_font_variant(
        &mut self,
        family: impl Into<String>,
        bytes: &[u8],
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        self.database.register(
            family.into(),
            FontSourceKind::Application,
            bytes.to_vec(),
            0,
            weight,
            style,
        )
    }

    pub fn register_font_collection_face(
        &mut self,
        family: impl Into<String>,
        bytes: &[u8],
        collection_index: u32,
    ) -> Result<FontId, FontLoadError> {
        self.database.register(
            family.into(),
            FontSourceKind::Application,
            bytes.to_vec(),
            collection_index,
            FontWeight::REGULAR,
            FontStyle::Normal,
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn register_system_face(
        &mut self,
        family: &str,
        bytes: &[u8],
        collection_index: u32,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        self.database.register(
            family.to_owned(),
            FontSourceKind::System,
            bytes.to_vec(),
            collection_index,
            weight,
            style,
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn add_family_alias(&mut self, id: FontId, family: &str) {
        self.database.add_alias(id, family);
    }

    pub fn set_default_family(&mut self, role: FontRole, families: FontFamilyList) {
        self.defaults[role as usize] = families;
    }

    pub fn default_family(&self, role: FontRole) -> &FontFamilyList {
        &self.defaults[role as usize]
    }

    pub fn resolve_font(&self, request: &FontRequest) -> FontResolution {
        let requested = self.resolve_requested_chain(request);
        if let Some(id) = requested.first().copied() {
            return self.resolution_for(Some(id), false);
        }
        let chain = self.resolve_chain(request);
        self.resolution_for(chain.first().copied(), true)
    }

    pub fn resolve_fallback(&self, request: &FontRequest, character: char) -> FontResolution {
        let requested = self.resolve_requested_chain(request);
        let requested_ids = requested.iter().copied().collect::<HashSet<_>>();
        let chain = self.resolve_chain(request);
        for id in chain {
            if self
                .database
                .font(id)
                .is_some_and(|font| font.has_glyph(character))
            {
                return self.resolution_for(Some(id), !requested_ids.contains(&id));
            }
        }
        self.resolution_for(self.built_in, true)
    }

    pub(crate) fn resolve_chain(&self, request: &FontRequest) -> Vec<FontId> {
        let mut result = self.resolve_requested_chain(request);
        result.extend(self.sorted_faces(&self.system_ui, request));
        result.extend(self.system_fallbacks.iter().copied());
        if let Some(id) = self.built_in {
            result.push(id);
        }
        deduplicate(&mut result);
        result
    }

    fn resolve_requested_chain(&self, request: &FontRequest) -> Vec<FontId> {
        let families = request
            .families
            .as_ref()
            .unwrap_or_else(|| self.default_family(request.role));
        let mut result = Vec::new();
        for family in families.families() {
            match family {
                FontFamily::Named(name) => {
                    let mut matches = self
                        .database
                        .faces
                        .iter()
                        .enumerate()
                        .filter(|(_, face)| {
                            face.family_names
                                .iter()
                                .any(|candidate| candidate.eq_ignore_ascii_case(name))
                        })
                        .collect::<Vec<_>>();
                    matches.sort_by_key(|(_, face)| face_rank(face, request));
                    result.extend(matches.into_iter().map(|(index, _)| FontId(index as u16)));
                }
                FontFamily::SystemUi | FontFamily::SansSerif => {
                    result.extend(self.sorted_faces(&self.system_ui, request));
                }
                FontFamily::Monospace => {
                    result.extend(self.sorted_faces(&self.monospace, request));
                }
            }
        }
        deduplicate(&mut result);
        result
    }

    fn sorted_faces(&self, ids: &[FontId], request: &FontRequest) -> Vec<FontId> {
        let mut ids = ids.to_vec();
        ids.sort_by_key(|id| {
            self.database
                .faces
                .get(id.0 as usize)
                .map(|face| face_rank(face, request))
                .unwrap_or((FontSourceKind::BuiltIn, 1, u16::MAX))
        });
        ids
    }

    pub(crate) fn chain_with_primary(&self, primary: FontId) -> Vec<FontId> {
        let mut result = vec![primary];
        result.extend(self.resolve_chain(&FontRequest::default()));
        deduplicate(&mut result);
        result
    }

    pub(crate) fn font(&self, id: FontId) -> Option<&Font> {
        self.database.font(id)
    }

    pub(crate) fn fonts(&self) -> impl Iterator<Item = &Font> {
        self.database.fonts()
    }

    pub fn register_system_fonts(&mut self) -> FontRegistrationReport {
        if self.system_fonts_registered {
            return FontRegistrationReport::default();
        }
        let report = super::system::register_system_fonts(self);
        self.system_fonts_registered = true;
        report
    }

    pub(crate) fn push_system_ui(&mut self, id: FontId) {
        self.system_ui.push(id);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn push_system_fallback(&mut self, id: FontId) {
        self.system_fallbacks.push(id);
    }

    pub(crate) fn push_monospace(&mut self, id: FontId) {
        self.monospace.push(id);
    }

    fn resolution_for(&self, id: Option<FontId>, fallback: bool) -> FontResolution {
        let Some(id) = id else {
            return FontResolution {
                font: None,
                family: None,
                source: None,
                status: FontResolutionStatus::Unresolved,
            };
        };
        let Some(face) = self.database.faces.get(id.0 as usize) else {
            return FontResolution {
                font: None,
                family: None,
                source: None,
                status: FontResolutionStatus::Unresolved,
            };
        };
        let status = if face.source == FontSourceKind::BuiltIn {
            FontResolutionStatus::BuiltInFallback
        } else if fallback {
            FontResolutionStatus::Fallback
        } else {
            FontResolutionStatus::Exact
        };
        FontResolution {
            font: Some(id),
            family: face.family_names.first().cloned(),
            source: Some(face.source),
            status,
        }
    }
}

impl Default for FontManager {
    fn default() -> Self {
        Self::platform_default()
    }
}

fn face_rank(face: &FontFace, request: &FontRequest) -> (FontSourceKind, u8, u16) {
    (
        face.source,
        u8::from(face.style != request.style),
        face.weight.0.abs_diff(request.weight.0),
    )
}

fn deduplicate(ids: &mut Vec<FontId>) {
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(*id));
}

fn builtin_font() -> Option<Arc<Font>> {
    static BUILTIN: OnceLock<Option<Arc<Font>>> = OnceLock::new();
    BUILTIN
        .get_or_init(|| {
            Font::from_bytes(BUILTIN_FONT, FontSettings::default())
                .ok()
                .map(Arc::new)
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_family_parser_preserves_named_and_generic_fallbacks() {
        let list = FontFamilyList::parse_css(
            r#""PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif"#,
        )
        .unwrap();
        assert_eq!(list.families().len(), 4);
        assert_eq!(list.families()[0], FontFamily::named("PingFang SC"));
        assert_eq!(list.families()[2], FontFamily::SystemUi);
    }

    #[test]
    fn missing_named_family_reaches_builtin_chinese_fallback() {
        let manager = FontManager::new();
        let request = FontRequest::families(FontFamilyList::new([FontFamily::named("Missing")]));
        let resolution = manager.resolve_fallback(&request, '中');
        assert_eq!(resolution.status, FontResolutionStatus::BuiltInFallback);
        assert_eq!(resolution.source, Some(FontSourceKind::BuiltIn));
    }

    #[test]
    fn bundled_ui_font_is_the_cross_platform_latin_default() {
        let manager = FontManager::new();
        let resolution = manager.resolve_fallback(&FontRequest::default(), 'A');
        assert_eq!(resolution.family.as_deref(), Some(UI_FAMILY));
        assert_eq!(resolution.source, Some(FontSourceKind::Application));
        assert_eq!(resolution.status, FontResolutionStatus::Exact);
    }

    #[test]
    fn bundled_monospace_font_is_the_cross_platform_code_default() {
        let manager = FontManager::new();
        let resolution = manager.resolve_fallback(
            &FontRequest::role(FontRole::Code).with_weight(FontWeight::SEMIBOLD),
            'A',
        );
        assert_eq!(resolution.family.as_deref(), Some(MONOSPACE_FAMILY));
        assert_eq!(resolution.source, Some(FontSourceKind::Application));
        assert_eq!(resolution.status, FontResolutionStatus::Exact);
    }

    #[test]
    fn invalid_application_font_is_recoverable() {
        let mut manager = FontManager::new();
        assert!(matches!(
            manager.register_font("Broken", b"not a font"),
            Err(FontLoadError::Invalid(_))
        ));
    }

    #[test]
    fn requested_weight_and_style_select_the_closest_registered_face() {
        let mut manager = FontManager::empty();
        let regular = manager
            .register_font_variant(
                "Typography Test",
                BUILTIN_FONT,
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
            .unwrap();
        let semibold_italic = manager
            .register_font_variant(
                "Typography Test",
                BUILTIN_FONT,
                FontWeight::SEMIBOLD,
                FontStyle::Italic,
            )
            .unwrap();
        let families = FontFamilyList::new([FontFamily::named("Typography Test")]);

        assert_eq!(
            manager
                .resolve_font(&FontRequest::families(families.clone()))
                .font,
            Some(regular)
        );
        assert_eq!(
            manager
                .resolve_font(
                    &FontRequest::families(families)
                        .with_weight(FontWeight::SEMIBOLD)
                        .with_style(FontStyle::Italic)
                )
                .font,
            Some(semibold_italic)
        );
    }

    #[test]
    fn empty_database_reports_unresolved_without_panicking() {
        let manager = FontManager::empty();
        assert_eq!(
            manager
                .resolve_fallback(&FontRequest::default(), 'A')
                .status,
            FontResolutionStatus::Unresolved
        );
    }

    #[test]
    fn registering_system_fonts_is_idempotent() {
        let mut manager = FontManager::new();
        let _ = manager.register_system_fonts();
        let count = manager.database().len();
        let second = manager.register_system_fonts();
        assert_eq!(manager.database().len(), count);
        assert_eq!(second.registered, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_platform_default_prefers_the_bundled_face_for_latin() {
        let manager = FontManager::platform_default();
        let resolution = manager.resolve_fallback(&FontRequest::default(), 'A');
        assert_eq!(resolution.family.as_deref(), Some(UI_FAMILY));
        assert_eq!(resolution.source, Some(FontSourceKind::Application));
    }
}
