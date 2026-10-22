//! Explicit supported commands and mathematical atom classification.

use super::AtomClass;

pub(super) fn classify(character: char) -> AtomClass {
    match character {
        '+' | '-' | '−' | '±' | '∓' | '×' | '·' | '÷' | '⋅' => AtomClass::Binary,
        '=' | '<' | '>' | '≤' | '≥' | '≠' | '≈' | '≡' | '∈' | '∉' | '→' | '↔' => {
            AtomClass::Relation
        }
        '(' | '[' | '{' => AtomClass::Open,
        ')' | ']' | '}' => AtomClass::Close,
        ',' | ';' | ':' => AtomClass::Punctuation,
        _ => AtomClass::Ordinary,
    }
}

pub(super) fn command_symbol(command: &str) -> Option<char> {
    Some(match command {
        "alpha" => 'α',
        "beta" => 'β',
        "gamma" => 'γ',
        "theta" => 'θ',
        "pi" => 'π',
        "Delta" => 'Δ',
        "pm" => '±',
        "times" => '×',
        "cdot" => '·',
        "div" => '÷',
        "le" | "leq" => '≤',
        "ge" | "geq" => '≥',
        "ne" | "neq" => '≠',
        "infty" => '∞',
        _ => return None,
    })
}

/// Character escapes accepted in both mathematics and plain `\text` content.
pub(super) fn escaped_character(character: char) -> Option<char> {
    match character {
        '{' | '}' | '_' | '%' | '&' | '#' | '$' | '\\' | ' ' => Some(character),
        _ => None,
    }
}

pub(super) fn command_space(command: &str) -> Option<f32> {
    Some(match command {
        "," => 1.0 / 6.0,
        ":" => 2.0 / 9.0,
        ";" => 5.0 / 18.0,
        "!" => -1.0 / 6.0,
        "quad" => 1.0,
        "qquad" => 2.0,
        _ => return None,
    })
}
