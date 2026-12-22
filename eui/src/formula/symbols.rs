//! 显式列出受支持的命令与数学原子分类。

use super::AtomClass;

/// 按受支持字符确定数学原子类别，未特列字符视为普通原子。
pub(super) fn classify(character: char) -> AtomClass {
    match character {
        '+' | '-' | '−' | '±' | '∓' | '×' | '·' | '÷' | '⋅' => AtomClass::Binary,
        '=' | '<' | '>' | '≤' | '≥' | '≠' | '≈' | '≡' | '∈' | '∉' | '→' | '↔' | '⇒' | '⇐' | '⇔' => {
            AtomClass::Relation
        }
        '(' | '[' | '{' => AtomClass::Open,
        ')' | ']' | '}' => AtomClass::Close,
        ',' | ';' | ':' => AtomClass::Punctuation,
        _ => AtomClass::Ordinary,
    }
}

/// 将显式支持的命令名映射到 Unicode 符号，未知命令返回 None。
pub(super) fn command_symbol(command: &str) -> Option<char> {
    Some(match command {
        "alpha" => 'α',
        "beta" => 'β',
        "gamma" => 'γ',
        "delta" => 'δ',
        "epsilon" => 'ϵ',
        "theta" => 'θ',
        "lambda" => 'λ',
        "mu" => 'μ',
        "pi" => 'π',
        "sigma" => 'σ',
        "phi" => 'ϕ',
        "psi" => 'ψ',
        "omega" => 'ω',
        "Delta" => 'Δ',
        "Pi" => 'Π',
        "Sigma" => 'Σ',
        "Omega" => 'Ω',
        "pm" => '±',
        "mp" => '∓',
        "times" => '×',
        "cdot" => '·',
        "div" => '÷',
        "le" | "leq" => '≤',
        "ge" | "geq" => '≥',
        "ne" | "neq" => '≠',
        "approx" => '≈',
        "equiv" => '≡',
        "in" => '∈',
        "notin" => '∉',
        "to" | "rightarrow" => '→',
        "leftrightarrow" => '↔',
        "Rightarrow" | "implies" => '⇒',
        "Leftarrow" => '⇐',
        "Leftrightarrow" | "iff" => '⇔',
        "infty" => '∞',
        "partial" => '∂',
        "nabla" => '∇',
        "int" => '∫',
        "sum" => '∑',
        "prod" => '∏',
        _ => return None,
    })
}

/// 数学表达式与普通 `\text` 内容共同支持的字符转义。
pub(super) fn escaped_character(character: char) -> Option<char> {
    match character {
        '{' | '}' | '_' | '%' | '&' | '#' | '$' | '\\' | ' ' => Some(character),
        _ => None,
    }
}

/// 返回受支持间距命令的 em 值，包含有界负间距。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_implication_symbols_supported() {
        assert_eq!(command_symbol("Rightarrow"), Some('⇒'));
        assert_eq!(command_symbol("implies"), Some('⇒'));
        assert_eq!(command_symbol("Leftarrow"), Some('⇐'));
        assert_eq!(command_symbol("Leftrightarrow"), Some('⇔'));
        assert_eq!(command_symbol("iff"), Some('⇔'));
        assert_eq!(classify('⇒'), AtomClass::Relation);
        assert_eq!(classify('⇐'), AtomClass::Relation);
        assert_eq!(classify('⇔'), AtomClass::Relation);
    }
}
