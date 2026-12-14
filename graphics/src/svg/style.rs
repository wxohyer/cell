//! Bounded inline declarations for the existing presentation profile, not a stylesheet engine.
use super::SvgError;

const DECLARATIONS_PER_ELEMENT: usize = 32;
const STYLE_BYTES_PER_ELEMENT: usize = 4096;

pub(super) struct InlineStyle<'a>(Vec<(&'static str, &'a str, bool)>);

impl<'a> InlineStyle<'a> {
    pub(super) fn parse(source: &'a str) -> Result<Self, SvgError> {
        if source.len() > STYLE_BYTES_PER_ELEMENT {
            return Err(SvgError::Budget("inline SVG style bytes".into()));
        }
        let mut declarations = Vec::<(&'static str, &str, bool)>::new();
        for (index, declaration) in source
            .split(';')
            .map(str::trim_ascii)
            .filter(|s| !s.is_empty())
            .enumerate()
        {
            if index >= DECLARATIONS_PER_ELEMENT {
                return Err(SvgError::Budget("inline SVG declarations".into()));
            }
            let (raw_name, value) = declaration
                .split_once(':')
                .ok_or_else(|| SvgError::Invalid("SVG style requires property: value".into()))?;
            let raw_name = raw_name.trim_ascii();
            let name = PROPERTIES
                .iter()
                .copied()
                .find(|name| name.eq_ignore_ascii_case(raw_name))
                .ok_or_else(|| SvgError::Unsupported(format!("SVG style property {raw_name}")))?;
            let (value, important) = match value.rsplit_once('!') {
                Some((value, priority))
                    if priority.trim_ascii().eq_ignore_ascii_case("important") =>
                {
                    (value, true)
                }
                Some(_) => return Err(SvgError::Invalid(format!("SVG style priority: {name}"))),
                None => (value, false),
            };
            let value = value.trim_ascii();
            if value.is_empty()
                || value.contains(['{', '}', '\\', '@', '!'])
                || value.contains("/*")
            {
                return Err(SvgError::Invalid(format!("SVG style value: {name}")));
            }
            if let Some(existing) = declarations.iter_mut().find(|entry| entry.0 == name) {
                if important || !existing.2 {
                    *existing = (name, value, important);
                }
            } else {
                declarations.push((name, value, important));
            }
        }
        Ok(Self(declarations))
    }

    pub(super) fn properties(&self) -> impl Iterator<Item = (&'static str, &'a str)> + '_ {
        self.0.iter().map(|&(name, value, _)| (name, value))
    }

    pub(super) fn overrides(&self, name: &str) -> bool {
        self.0.iter().any(|entry| entry.0 == name)
    }
}

// Only properties that already have the same validator and renderer treatment
// as presentation attributes. No layout CSS, selectors, layers, or variables.
const PROPERTIES: &[&str] = &[
    "color",
    "display",
    "fill",
    "fill-opacity",
    "fill-rule",
    "opacity",
    "paint-order",
    "shape-rendering",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "visibility",
];
