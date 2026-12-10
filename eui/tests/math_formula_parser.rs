#![cfg(feature = "math-formula")]
use eui::formula::{FormulaDiagnosticCode, FormulaLimits, validate_formula_source};

fn valid(source: &str) {
    assert_eq!(
        validate_formula_source(source, FormulaLimits::default()),
        Ok(()),
        "{source:?}"
    );
}

fn invalid(source: &str, code: FormulaDiagnosticCode) {
    let error = validate_formula_source(source, FormulaLimits::default()).unwrap_err();
    assert_eq!(error.code, code, "{source:?}: {error}");
    assert!(error.span.start <= error.span.end && error.span.end <= source.len());
    assert!(source.is_char_boundary(error.span.start));
    assert!(source.is_char_boundary(error.span.end));
    assert!(!error.message.is_empty());
    assert!(error.message.len() <= 512);
}

#[test]
fn teaching_examples_and_equivalent_script_orders_validate_without_fonts() {
    for source in [
        "",
        " \n\t ",
        "12.5+Δ",
        "y=ax^2+bx+c",
        "y=a(x-h)^2+k",
        r"x=-\frac{b}{2a}",
        r"x_{1,2}=\frac{-b\pm\sqrt{b^2-4ac}}{2a}",
        r"\frac{1}{1+\frac{1}{x}}",
        r"\sqrt{1+\sqrt{x}}",
        r"\left(\frac{x+1}{x-1}\right)^2",
        r"x_i^2",
        r"x^2_i",
        r"\frac12",
        r"\dfrac{a}{b}+\tfrac12",
        r"\mathrm{sin}(x)",
        r"\text{当 }a>0",
        r"\left. x \right|",
        r"\left\{x\right\}",
        r"\alpha\beta\gamma\delta\epsilon\theta\lambda\mu\pi\sigma\phi\psi\omega\Delta\Pi\Sigma\Omega",
        r"\pm\mp\times\cdot\div\le\leq\ge\geq\ne\neq\approx\equiv\in\notin\to\rightarrow\leftrightarrow\infty",
        r"\int_0^\infty e^{-x^2}\,dx=\frac{\sqrt{\pi}}{2}",
        r"\sum_{i=1}^n i=\frac{n(n+1)}{2}",
        r"\prod_{k=1}^n k=n!",
        r"\partial f/\partial x+\nabla f",
        r"\{\}\_\%\&\#",
        r"a\,b\:c\;d\!e\quad f\qquad g",
    ] {
        valid(source);
    }
}

#[test]
fn two_column_environments_validate_and_reject_invalid_topology() {
    for source in [
        r"\begin{aligned}y&=x^2-2x-3\\&=(x-1)^2-4\end{aligned}",
        r"\begin{cases}x^2&x\geq0\\-x&x<0\end{cases}",
    ] {
        valid(source);
    }
    for source in [
        r"a&b",
        r"a\\b",
        r"\begin{aligned}a&b&c\end{aligned}",
        r"\begin{aligned}a&b\end{cases}",
        r"\end{aligned}",
    ] {
        invalid(source, FormulaDiagnosticCode::Syntax);
    }
    invalid(
        r"\begin{matrix}a&b\end{matrix}",
        FormulaDiagnosticCode::Unsupported,
    );
}

#[test]
fn malformed_sources_report_bounded_utf8_diagnostics() {
    for source in [
        "中{",
        "中}",
        "中^",
        "x^2^3",
        "x_1_2",
        r"\frac{a}",
        r"\sqrt",
        r"\left(x",
        r"x\right)",
        "\u{0000}",
        "x\u{001b}y",
    ] {
        invalid(source, FormulaDiagnosticCode::Syntax);
    }
    for source in [
        "$x$",
        r"\(x\)",
        r"\unknown",
        r"\sqrt[3]{x}",
        r"\mathit{x}",
        r"\input{file}",
        r"\newcommand{x}{y}",
    ] {
        invalid(source, FormulaDiagnosticCode::Unsupported);
    }
}

#[test]
fn tightened_budgets_and_hard_ceiling_reject_before_unbounded_work() {
    for (source, limits) in [
        (
            "中x".to_owned(),
            FormulaLimits {
                max_source_bytes: 3,
                ..Default::default()
            },
        ),
        (
            "{{{x}}}".to_owned(),
            FormulaLimits {
                max_depth: 2,
                ..Default::default()
            },
        ),
        (
            "abc".to_owned(),
            FormulaLimits {
                max_nodes: 2,
                ..Default::default()
            },
        ),
        (
            "abc".to_owned(),
            FormulaLimits {
                max_tokens: 2,
                ..Default::default()
            },
        ),
        (
            r"\text{abc}".to_owned(),
            FormulaLimits {
                max_glyphs: 2,
                ..Default::default()
            },
        ),
        (
            r"\begin{aligned}a&b\\c&d\end{aligned}".to_owned(),
            FormulaLimits {
                max_rows: 1,
                ..Default::default()
            },
        ),
        (
            "x".repeat(8193),
            FormulaLimits {
                max_source_bytes: usize::MAX,
                ..Default::default()
            },
        ),
    ] {
        let error = validate_formula_source(&source, limits).unwrap_err();
        assert_eq!(error.code, FormulaDiagnosticCode::Budget, "{error}");
        assert!(error.span.end <= source.len());
        assert!(
            source.is_char_boundary(error.span.start) && source.is_char_boundary(error.span.end)
        );
    }
    let exact = FormulaLimits {
        max_source_bytes: 3,
        ..Default::default()
    };
    assert!(validate_formula_source("中", exact).is_ok());
}

#[test]
fn deeply_nested_and_oversized_sources_fail_recoverably() {
    invalid(
        &format!("{}x{}", "{".repeat(4096), "}".repeat(4096)),
        FormulaDiagnosticCode::Budget,
    );
    invalid(&"中".repeat(3000), FormulaDiagnosticCode::Budget);
    // 解析失败不保留可能污染后续调用的可变全局状态。
    valid(r"\frac12+x_1^2");
}

#[test]
fn long_unknown_commands_keep_full_spans_and_short_messages() {
    let source = format!("\\{}", "a".repeat(1000));
    invalid(&source, FormulaDiagnosticCode::Unsupported);
    let error = validate_formula_source(&source, FormulaLimits::default()).unwrap_err();
    assert_eq!(error.span, 0..source.len());
}

#[test]
fn mixed_utf8_and_structure_inputs_never_panic_or_return_broken_spans() {
    let alphabet = [
        '中', 'α', 'x', '{', '}', '\\', '^', '_', '&', '$', ' ', '\n',
    ];
    let mut seed = 0x4631_u64;
    for length in 0..180 {
        let mut source = String::new();
        for _ in 0..length {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            source.push(alphabet[(seed >> 32) as usize % alphabet.len()]);
        }
        if let Err(error) = validate_formula_source(&source, FormulaLimits::default()) {
            assert!(
                error.span.start <= error.span.end && error.span.end <= source.len(),
                "{error:?}"
            );
            assert!(
                source.is_char_boundary(error.span.start)
                    && source.is_char_boundary(error.span.end),
                "{error:?}"
            );
            assert!(error.message.len() <= 512);
        }
    }
}
