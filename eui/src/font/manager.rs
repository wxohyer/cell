//! Font registration, family matching, and fallback resolution.

use std::{
    collections::HashSet,
    sync::{Arc, OnceLock},
};

use super::{
    cache::{FontCacheStats, ParsedFaceCache},
    data::{FaceBytes, FaceData},
};
use fontdue::Font;

use super::{FontId, FontLoadError};

const BUILTIN_FAMILY: &str = "Cell SimSun Fallback";
const UI_FAMILY: &str = "Cell Inter";
const MONOSPACE_FAMILY: &str = "Cell JetBrains Mono";
/// Explicit math-only family; never added to ordinary UI fallback chains.
pub(crate) const MATH_FAMILY: &str = "Cell Math";
include!(concat!(env!("OUT_DIR"), "/bundled_fonts.rs"));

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
    data: Arc<FaceData>,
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

    fn register_data(
        &mut self,
        family: String,
        source: FontSourceKind,
        data: Arc<FaceData>,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        let index = u16::try_from(self.faces.len()).map_err(|_| FontLoadError::TooManyFonts)?;
        self.faces.push(FontFace {
            family_names: vec![family],
            source,
            weight,
            style,
            data,
        });
        Ok(FontId(index))
    }

    fn application_data(
        &self,
        bytes: &[u8],
        collection_index: u32,
    ) -> Result<Arc<FaceData>, FontLoadError> {
        // Registration, not frame execution. Compare exact immutable bytes to reuse aliases and
        // styles of the same face without relying on a lossy hash or a family-name cache key.
        if let Some(face) = self
            .faces
            .iter()
            .find(|face| face.data.same_application(bytes, collection_index))
        {
            return Ok(face.data.clone());
        }
        FaceData::new(FaceBytes::Application(Arc::from(bytes)), collection_index)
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

    fn data(&self, id: FontId) -> Option<&Arc<FaceData>> {
        self.faces.get(id.0 as usize).map(|face| &face.data)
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
    cache: Arc<ParsedFaceCache>,
}

impl FontManager {
    /// Creates a manager with deterministic UI and monospace faces plus Cell's
    /// built-in CJK font as the final fallback. Corrupt bundled faces are
    /// skipped instead of preventing the UI from starting.
    pub fn new() -> Self {
        let mut manager = Self::empty();
        manager.register_bundled_defaults();
        if let Ok(data) = bundled_source(Bundled::Chinese)
            && let Ok(id) = manager.database.register_data(
                BUILTIN_FAMILY.to_owned(),
                FontSourceKind::BuiltIn,
                data,
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
        {
            manager.built_in = Some(id);
        }
        // Append after the original five bundled faces to preserve FontId stability.
        // Registration keeps immutable bytes and metadata only; outlines remain lazy.
        manager.register_bundled_math();
        manager
    }

    fn register_bundled_math(&mut self) {
        for (source, style) in [
            (Bundled::MathRegular, FontStyle::Normal),
            (Bundled::MathItalic, FontStyle::Italic),
        ] {
            if let Ok(data) = bundled_source(source) {
                let _ = self.database.register_data(
                    MATH_FAMILY.to_owned(),
                    FontSourceKind::Application,
                    data,
                    FontWeight::REGULAR,
                    style,
                );
            }
        }
    }

    fn register_bundled_defaults(&mut self) {
        for (source, weight, monospace) in [
            (Bundled::UiRegular, FontWeight::REGULAR, false),
            (Bundled::UiSemibold, FontWeight::SEMIBOLD, false),
            (Bundled::MonoRegular, FontWeight::REGULAR, true),
            (Bundled::MonoSemibold, FontWeight::SEMIBOLD, true),
        ] {
            if let Ok(data) = bundled_source(source)
                && let Ok(id) = self.database.register_data(
                    if monospace {
                        MONOSPACE_FAMILY
                    } else {
                        UI_FAMILY
                    }
                    .to_owned(),
                    FontSourceKind::Application,
                    data,
                    weight,
                    FontStyle::Normal,
                )
            {
                if monospace {
                    self.push_monospace(id);
                } else {
                    self.push_system_ui(id);
                }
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
            cache: ParsedFaceCache::shared(),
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
        self.register_font_variant(family, bytes, FontWeight::REGULAR, FontStyle::Normal)
    }

    pub fn register_font_variant(
        &mut self,
        family: impl Into<String>,
        bytes: &[u8],
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        let data = self.database.application_data(bytes, 0)?;
        // Explicit application registration retains its synchronous fontdue validation/error
        // contract. Builtin/system catalog registration deliberately does not expand outlines.
        self.cache.acquire(&data)?;
        self.database.register_data(
            family.into(),
            FontSourceKind::Application,
            data,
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
        let data = self.database.application_data(bytes, collection_index)?;
        self.cache.acquire(&data)?;
        self.database.register_data(
            family.into(),
            FontSourceKind::Application,
            data,
            FontWeight::REGULAR,
            FontStyle::Normal,
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn register_system_face(
        &mut self,
        family: &str,
        database: Arc<fontdb::Database>,
        id: fontdb::ID,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<FontId, FontLoadError> {
        let data = super::data::system_data(database, id)?;
        self.database.register_data(
            family.to_owned(),
            FontSourceKind::System,
            data,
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
                .data(id)
                .and_then(|data| data.covered(&[character]).ok())
                .is_some_and(|coverage| coverage[0])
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

    /// Checks actual cmap coverage without preparing outlines or accepting replacement glyphs.
    pub(crate) fn formula_text_supported(&self, text: &str, request: &FontRequest) -> bool {
        let mut remaining: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        for id in self.resolve_chain(request) {
            let Some(data) = self.database.data(id) else {
                continue;
            };
            if let Ok(covered) = data.covered(&remaining) {
                remaining = remaining
                    .into_iter()
                    .zip(covered)
                    .filter_map(|(c, present)| (!present).then_some(c))
                    .collect();
                if remaining.is_empty() {
                    return true;
                }
            }
        }
        remaining.is_empty()
    }

    pub(crate) fn chain_with_primary(&self, primary: FontId) -> Vec<FontId> {
        let mut result = vec![primary];
        result.extend(self.resolve_chain(&FontRequest::default()));
        deduplicate(&mut result);
        result
    }

    pub(crate) fn font(&self, id: FontId) -> Result<Arc<Font>, FontLoadError> {
        let source = self.database.data(id).ok_or(FontLoadError::Invalid(
            "font identity is not registered in this atlas",
        ))?;
        self.cache.acquire(source)
    }

    #[cfg(test)]
    pub(super) fn candidate_source(&self, id: FontId) -> Result<Arc<FaceData>, FontLoadError> {
        self.database
            .data(id)
            .cloned()
            .ok_or(FontLoadError::Invalid(
                "font identity is not registered in this atlas",
            ))
    }

    /// Process-wide parsed-outline cache only; the counts exclude glyph atlas and layout bytes.
    pub fn parsed_font_cache_stats(&self) -> FontCacheStats {
        self.cache.stats()
    }

    /// Explicit idle/pressure action. It never removes a catalog identity or caller-held Arc.
    pub fn trim_unused_parsed_fonts(&self) -> usize {
        self.cache.trim_unused()
    }

    #[cfg(test)]
    pub(super) fn isolate_parsed_cache(&mut self) {
        self.cache = ParsedFaceCache::isolated();
    }

    pub(super) fn prepare_text(
        &self,
        text: &str,
        chain: &[FontId],
    ) -> Result<PreparedFonts, FontLoadError> {
        let mut candidates = chain
            .iter()
            .copied()
            .filter(|id| self.database.data(*id).is_some())
            .collect::<Vec<_>>();
        let mut last_error = FontLoadError::Invalid("no usable font face is registered");
        loop {
            if candidates.is_empty() {
                return Err(last_error);
            }
            let mut selected = std::collections::HashMap::new();
            let mut unresolved = text
                .chars()
                .filter(|c| !c.is_control())
                .collect::<HashSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            let mut invalid = Vec::new();
            for id in &candidates {
                if unresolved.is_empty() {
                    break;
                }
                let data = self.database.data(*id).unwrap();
                match data.covered(&unresolved) {
                    Ok(covered) => {
                        let mut remaining = Vec::new();
                        for (character, covered) in unresolved.into_iter().zip(covered) {
                            if covered {
                                selected.insert(character, *id);
                            } else {
                                remaining.push(character);
                            }
                        }
                        unresolved = remaining;
                    }
                    Err(error) => {
                        invalid.push(*id);
                        last_error = error;
                    }
                }
            }
            if !invalid.is_empty() {
                candidates.retain(|id| !invalid.contains(id));
                continue;
            }
            let last = *candidates.last().unwrap();
            for character in unresolved {
                selected.insert(character, last);
            }
            for character in text.chars().filter(|c| c.is_control()) {
                selected.insert(character, candidates[0]);
            }
            let mut ids = selected.values().copied().collect::<Vec<_>>();
            ids.sort_by_key(|id| id.0);
            ids.dedup();
            let mut fonts = Vec::new();
            for id in &ids {
                match self.font(*id) {
                    Ok(font) => fonts.push(font),
                    Err(error) => {
                        invalid.push(*id);
                        last_error = error;
                    }
                }
            }
            if !invalid.is_empty() {
                drop(fonts);
                candidates.retain(|id| !invalid.contains(id));
                continue;
            }
            return Ok(PreparedFonts {
                ids,
                fonts,
                selected,
            });
        }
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

#[derive(Clone, Copy)]
enum Bundled {
    UiRegular,
    UiSemibold,
    MonoRegular,
    MonoSemibold,
    Chinese,
    MathRegular,
    MathItalic,
}
fn bundled_source(which: Bundled) -> Result<Arc<FaceData>, FontLoadError> {
    static SOURCES: OnceLock<[Result<Arc<FaceData>, FontLoadError>; 7]> = OnceLock::new();
    SOURCES.get_or_init(|| {
        [
            UI_REGULAR_FONT,
            UI_SEMIBOLD_FONT,
            MONOSPACE_REGULAR_FONT,
            MONOSPACE_SEMIBOLD_FONT,
            BUILTIN_FONT,
            MATH_REGULAR_FONT,
            MATH_ITALIC_FONT,
        ]
        .map(|bytes| FaceData::new(FaceBytes::Static(bytes), 0))
    })[which as usize]
        .clone()
}

pub(super) struct PreparedFonts {
    pub ids: Vec<FontId>,
    pub fonts: Vec<Arc<Font>>,
    pub selected: std::collections::HashMap<char, FontId>,
}
impl PreparedFonts {
    pub fn dense_index(&self, character: char) -> usize {
        self.ids
            .iter()
            .position(|id| Some(id) == self.selected.get(&character))
            .unwrap_or(0)
    }
}
#[cfg(test)]
pub(super) fn test_font_bytes() -> &'static [u8] {
    UI_REGULAR_FONT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_catalog_and_cjk_coverage_do_not_expand_any_outlines() {
        let mut manager = FontManager::new();
        manager.cache = ParsedFaceCache::isolated();
        assert_eq!(manager.database().len(), 7);
        assert_eq!(
            manager
                .resolve_fallback(&FontRequest::default(), '中')
                .source,
            Some(FontSourceKind::BuiltIn)
        );
        assert_eq!(manager.parsed_font_cache_stats().parses, 0);
        let prepared = manager
            .prepare_text("Latin 123", &manager.resolve_chain(&FontRequest::default()))
            .unwrap();
        assert_eq!(prepared.fonts.len(), 1);
        assert_eq!(manager.parsed_font_cache_stats().parses, 1);
        assert_ne!(Some(prepared.ids[0]), manager.built_in);
    }

    #[test]
    fn bundled_math_faces_are_explicit_and_preserve_existing_ui_font_ids() {
        let manager = FontManager::new();
        let families: Vec<_> = manager
            .database
            .faces
            .iter()
            .map(|face| face.family_names[0].as_str())
            .collect();
        assert_eq!(
            &families[..4],
            &[UI_FAMILY, UI_FAMILY, MONOSPACE_FAMILY, MONOSPACE_FAMILY]
        );
        assert_eq!(manager.built_in, Some(FontId(4)));
        assert_eq!(&families[5..], &[MATH_FAMILY, MATH_FAMILY]);
        assert_eq!(
            manager.resolve_font(&FontRequest::default()).font,
            Some(FontId(0))
        );
        assert_eq!(
            manager
                .resolve_font(&FontRequest::role(FontRole::Monospace))
                .font,
            Some(FontId(2))
        );
        for (style, id, text) in [
            (FontStyle::Normal, 5, "0123456789+-=()√Δ∞"),
            (FontStyle::Italic, 6, "abcdefghijklmnopqrstuvwxyzαβγθλπσφω"),
        ] {
            let request =
                FontRequest::families(FontFamilyList::new([FontFamily::named(MATH_FAMILY)]))
                    .with_style(style);
            let resolved = manager.resolve_font(&request);
            assert_eq!(resolved.font, Some(FontId(id)));
            assert_eq!(resolved.family.as_deref(), Some(MATH_FAMILY));
            for ch in text.chars() {
                assert_eq!(
                    manager.resolve_fallback(&request, ch).font,
                    Some(FontId(id)),
                    "{ch} {style:?}"
                );
            }
        }
        // FontManager::new is also the wasm catalog: no platform discovery is needed.
        for family in [UI_FAMILY, MONOSPACE_FAMILY] {
            let request = FontRequest::families(FontFamilyList::new([FontFamily::named(family)]));
            assert_eq!(
                manager.resolve_font(&request).family.as_deref(),
                Some(family)
            );
        }
    }

    #[test]
    fn clone_keeps_local_registry_but_shares_selected_parsed_face() {
        let mut manager = FontManager::new();
        manager.cache = ParsedFaceCache::isolated();
        let original = manager
            .prepare_text("abc", &manager.resolve_chain(&FontRequest::default()))
            .unwrap();
        let mut cloned = manager.clone();
        cloned.register_font("Local Only", UI_REGULAR_FONT).unwrap();
        assert_eq!(cloned.database().len(), manager.database().len() + 1);
        let request = FontRequest::families(FontFamilyList::new([FontFamily::named("Local Only")]));
        assert_ne!(
            manager.resolve_font(&request).family.as_deref(),
            Some("Local Only")
        );
        let clone_prepared = cloned
            .prepare_text("abc", &cloned.resolve_chain(&request))
            .unwrap();
        assert!(Arc::ptr_eq(&original.fonts[0], &clone_prepared.fonts[0]));
        assert_eq!(manager.parsed_font_cache_stats().parses, 1);
    }

    #[test]
    fn dense_layout_indices_are_not_stable_font_ids() {
        let mut manager = FontManager::empty();
        manager.cache = ParsedFaceCache::isolated();
        manager.register_font("First", UI_REGULAR_FONT).unwrap();
        let last = manager.register_font("Last", UI_SEMIBOLD_FONT).unwrap();
        let prepared = manager.prepare_text("A", &[last]).unwrap();
        assert_eq!(last.0, 1);
        assert_eq!(prepared.ids, [last]);
        assert_eq!(prepared.dense_index('A'), 0);
        assert!(Arc::ptr_eq(
            &prepared.fonts[0],
            &manager.font(last).unwrap()
        ));
        drop(prepared);
        manager.trim_unused_parsed_fonts();
        assert!(manager.font(last).unwrap().has_glyph('A'));
        assert_eq!(
            manager
                .resolve_font(&FontRequest::families(FontFamilyList::new([
                    FontFamily::named("Last")
                ])))
                .font,
            Some(last)
        );
    }

    #[test]
    fn coverage_agrees_with_fontdue_without_compiling_unused_faces() {
        let source = bundled_source(Bundled::UiRegular).unwrap();
        let samples = ['A', 'z', 'é', '中', '\u{0301}', '🦀', '\u{10ffff}'];
        let coverage = source.covered(&samples).unwrap();
        let font = fontdue::Font::from_bytes(UI_REGULAR_FONT, Default::default()).unwrap();
        assert_eq!(coverage, samples.map(|character| font.has_glyph(character)));
    }

    #[test]
    fn unavailable_first_face_reaches_valid_fallback_without_reusing_ids() {
        let mut manager = FontManager::empty();
        manager.cache = ParsedFaceCache::isolated();
        let broken = manager
            .database
            .register_data(
                "Broken".into(),
                FontSourceKind::System,
                Arc::new(FaceData {
                    key: uuid::Uuid::new_v4(),
                    collection_index: 0,
                    bytes: FaceBytes::Application(Arc::from(&b"invalid font"[..])),
                }),
                FontWeight::REGULAR,
                FontStyle::Normal,
            )
            .unwrap();
        let good = manager.register_font("Good", UI_REGULAR_FONT).unwrap();
        let prepared = manager.prepare_text("abc", &[broken, good]).unwrap();
        assert_eq!(prepared.ids, [good]);
        assert_eq!(broken.0, 0);
        assert_eq!(good.0, 1);
    }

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
