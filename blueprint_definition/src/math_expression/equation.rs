//! 把等式记法转成既有解析器使用的算术 token，同步生成受限的排版文本。
//! 仅原文进入作品。类型、签名与求值共用数学表达式的内核。

use super::{MAX_MATH_EXPRESSION_NODES, MAX_MATH_IDENTIFIER_BYTES, Parser, Token};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Equation {
    pub label: String,
    pub latex: String,
}

pub(super) fn split(source: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    let bytes = source.as_bytes();
    for (i, &byte) in bytes.iter().enumerate() {
        match byte {
            b'(' | b'{' => depth += 1,
            b')' | b'}' => depth = depth.saturating_sub(1),
            b'=' if depth == 0
                && bytes.get(i + 1) != Some(&b'=')
                && (i == 0 || !matches!(bytes[i - 1], b'=' | b'!' | b'>' | b'<')) =>
            {
                return Some((&source[..i], &source[i + 1..]));
            }
            _ => {}
        }
    }
    None
}

pub(super) fn lower(left: &str, right: &str) -> Result<(Vec<Token>, Equation), String> {
    let mut input = Lowerer {
        rhs: right.trim(),
        rest: left.trim(),
        latex: String::new(),
        tokens: Vec::new(),
    };
    if !input.first().is_some_and(|c| c.is_ascii_alphabetic()) {
        return Err("等式左侧需要一个输出变量，例如 y".into());
    }
    let label = input.variable()?;
    if !input.rest.is_empty() {
        return Err("等式左侧只能是一个字母，可带数字下标".into());
    }
    input.latex.push('=');
    input.rest = input.rhs;
    input.sequence(0)?;
    if !input.rest.is_empty() {
        return Err("等式右侧有多余的右括号".into());
    }
    Ok((
        input.tokens,
        Equation {
            label,
            latex: input.latex,
        },
    ))
}

struct Lowerer<'a> {
    rhs: &'a str,
    rest: &'a str,
    latex: String,
    tokens: Vec<Token>,
}

impl<'a> Lowerer<'a> {
    fn first(&self) -> Option<u8> {
        self.rest.bytes().next()
    }

    fn take(&mut self, prefix: &str) -> bool {
        if let Some(tail) = self.rest.strip_prefix(prefix) {
            self.rest = tail.trim_start();
            true
        } else {
            false
        }
    }

    fn digits(&mut self) -> &'a str {
        let end = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        let digits = &self.rest[..end];
        self.rest = &self.rest[end..];
        digits
    }

    fn variable(&mut self) -> Result<String, String> {
        let mut name = self.rest[..1].to_owned();
        self.latex.push_str(&name);
        self.rest = &self.rest[1..];
        if self.take("_") {
            let braced = self.take("{");
            let digits = self.digits();
            if digits.is_empty() || (braced && !self.take("}")) {
                return Err("变量下标需要十进制数字，例如 x_1 或 x_{12}".into());
            }
            if digits.len() + 2 > MAX_MATH_IDENTIFIER_BYTES {
                return Err("带下标的变量名过长".into());
            }
            name.push('_');
            name.push_str(digits);
            self.latex.push_str("_{");
            self.latex.push_str(digits);
            self.latex.push('}');
        }
        Ok(name)
    }

    fn push(&mut self, token: Token) -> Result<(), String> {
        if self.tokens.len() >= MAX_MATH_EXPRESSION_NODES * 2 {
            return Err("数学表达式过于复杂，超出语法单元上限".into());
        }
        self.tokens.push(token);
        Ok(())
    }

    // 反斜杠命令按完整单词识别，避免将未知命令的后缀误当输入。
    fn command(&self) -> Option<&'a str> {
        let tail = self.rest.strip_prefix('\\')?;
        Some(&tail[..tail.bytes().take_while(u8::is_ascii_alphabetic).count()])
    }

    fn sequence(&mut self, depth: usize) -> Result<(), String> {
        Parser::check_depth(depth)?;
        let mut after_atom = false;
        let mut divisor = false;
        let mut bare_function = false;
        loop {
            self.rest = self.rest.trim_start();
            if self.rest.is_empty()
                || self.rest.starts_with([')', '}'])
                || self.command() == Some("right")
            {
                return Ok(());
            }
            if self.take("+") {
                self.push(Token::Plus)?;
                self.latex.push('+');
            } else if self.take("-") {
                self.push(Token::Minus)?;
                self.latex.push('-');
            } else if self.take("/") {
                self.push(Token::Slash)?;
                self.latex.push('/');
                divisor = true;
                after_atom = false;
                continue;
            } else if self.command() == Some("times") && self.take(r"\times") {
                self.push(Token::Star)?;
                self.latex.push_str(r"\times ");
            } else if self.take("*") || (self.command() == Some("cdot") && self.take(r"\cdot")) {
                self.push(Token::Star)?;
                self.latex.push_str(r"\cdot ");
            } else if self.take(",") {
                self.push(Token::Comma)?;
                self.latex.push_str(", ");
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if self.take("<=")
                || (self.command() == Some("le") && self.take(r"\le"))
                || (self.command() == Some("leq") && self.take(r"\leq"))
            {
                self.push(Token::Le)?;
                self.latex.push_str(r"\le ");
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if self.take(">=")
                || (self.command() == Some("ge") && self.take(r"\ge"))
                || (self.command() == Some("geq") && self.take(r"\geq"))
            {
                self.push(Token::Ge)?;
                self.latex.push_str(r"\ge ");
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if self.take("==") {
                self.push(Token::EqEq)?;
                self.latex.push('=');
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if self.take("!=")
                || (self.command() == Some("ne") && self.take(r"\ne"))
                || (self.command() == Some("neq") && self.take(r"\neq"))
            {
                self.push(Token::BangEq)?;
                self.latex.push_str(r"\ne ");
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if self.take("<") {
                self.push(Token::Lt)?;
                self.latex.push('<');
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if self.take(">") {
                self.push(Token::Gt)?;
                self.latex.push('>');
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if self.take("&&") {
                self.push(Token::AndAnd)?;
                self.latex.push_str(r"\&\&");
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if self.take("||") {
                self.push(Token::OrOr)?;
                self.latex.push_str("||");
                divisor = false;
                bare_function = false;
                after_atom = false;
                continue;
            } else if !after_atom && self.take("!") {
                self.push(Token::Bang)?;
                self.latex.push('!');
                continue;
            } else {
                if after_atom {
                    if bare_function {
                        return Err("函数参数后紧跟乘积，请用括号明确参数范围".into());
                    }
                    if divisor {
                        return Err("除号后的隐式乘法有歧义，请用括号明确分母范围".into());
                    }
                    if self
                        .first()
                        .is_some_and(|c| c.is_ascii_digit() || c == b'.')
                    {
                        return Err("请在数字前显式写乘号，或用 x_1 表示下标".into());
                    }
                    self.push(Token::Star)?;
                }
                bare_function = self.atom(depth)?;
                self.power(depth)?;
                after_atom = true;
                continue;
            }
            if after_atom {
                divisor = false;
            }
            after_atom = false;
        }
    }

    fn power(&mut self, depth: usize) -> Result<(), String> {
        self.rest = self.rest.trim_start();
        if !self.take("^") {
            return Ok(());
        }
        self.push(Token::StarStar)?;
        self.latex.push_str("^{");
        if self.rest.starts_with('{') {
            self.group(depth + 1, false)?;
        } else {
            if self.take("-") {
                self.push(Token::Minus)?;
                self.latex.push('-');
            }
            self.atom(depth + 1)?;
        }
        self.latex.push('}');
        if self.rest.trim_start().starts_with('^') {
            return Err("连续幂需要括号或花括号明确结合顺序".into());
        }
        Ok(())
    }

    fn group(&mut self, depth: usize, visible: bool) -> Result<(), String> {
        let scalable = self.take(r"\left");
        let (open, close) = if visible { ("(", ")") } else { ("{", "}") };
        if !self.take(open) || (scalable && !visible) {
            return Err(format!("此处需要 {open}…{close} 分组"));
        }
        self.push(Token::LParen)?;
        if visible {
            self.latex.push_str(if scalable { r"\left(" } else { "(" });
        }
        self.sequence(depth)?;
        if (scalable && !self.take(r"\right")) || !self.take(close) {
            return Err(format!("缺少匹配的右括号 {close}"));
        }
        if visible {
            self.latex.push_str(if scalable { r"\right)" } else { ")" });
        }
        self.push(Token::RParen)
    }

    // 返回是否消费了无括号的函数参数，以便拒绝 sin 2x 等有歧义的输入。
    fn atom(&mut self, depth: usize) -> Result<bool, String> {
        Parser::check_depth(depth)?;
        let command = self.command();
        if self.rest.starts_with('(') || command == Some("left") {
            self.group(depth + 1, true)?;
            return Ok(false);
        }
        if command == Some("frac") {
            self.take(r"\frac");
            self.push(Token::LParen)?;
            self.latex.push_str(r"\frac{");
            self.group(depth + 1, false)?;
            self.latex.push_str("}{");
            self.push(Token::Slash)?;
            self.group(depth + 1, false)?;
            self.latex.push('}');
            self.push(Token::RParen)?;
            return Ok(false);
        }
        // 文本函数和 pi 必须是完整单词。piano 等字母串不匹配 pi 前缀，
        // a*pi 的星号也不能直接省成 api，否则会改变原有的单字母乘积。
        let start = self.rhs.len() - self.rest.len();
        let continued = start > 0 && self.rhs.as_bytes()[start - 1].is_ascii_alphabetic();
        let word = if continued {
            ""
        } else {
            let len = self
                .rest
                .bytes()
                .take_while(u8::is_ascii_alphabetic)
                .count();
            &self.rest[..len]
        };
        let name = command.unwrap_or(word);
        if name == "pi" {
            self.take(if command.is_some() { r"\pi" } else { "pi" });
            self.latex.push_str(r"\pi ");
            self.push(Token::Number(std::f64::consts::PI))?;
            return Ok(false);
        }
        let is_math_builtin = matches!(
            name,
            "sin"
                | "cos"
                | "tan"
                | "asin"
                | "arcsin"
                | "acos"
                | "arccos"
                | "atan"
                | "arctan"
                | "atan2"
                | "sind"
                | "cosd"
                | "tand"
                | "radians"
                | "d2r"
                | "degrees"
                | "r2d"
                | "abs"
                | "floor"
                | "ceil"
                | "fceil"
                | "round"
                | "trunc"
                | "frac"
                | "sign"
                | "square"
                | "sqrt"
                | "exp"
                | "ln"
                | "loge"
                | "log10"
                | "log2"
                | "saturate"
                | "min"
                | "max"
                | "pow"
                | "power"
                | "fmod"
                | "mod"
                | "clamp"
                | "lerp"
                | "select"
        );
        if is_math_builtin {
            if command.is_some() {
                self.take("\\");
            }
            self.take(name);
            self.push(Token::Ident(name.to_owned()))?;
            if name == "sqrt" {
                self.latex.push_str(r"\sqrt{");
                self.group(depth + 1, self.rest.starts_with('('))?;
                self.latex.push('}');
                return Ok(false);
            }
            self.latex.push_str(r"\mathrm{");
            self.latex.push_str(name);
            self.latex.push('}');
            if self.rest.starts_with('(') || self.command() == Some("left") {
                self.group(depth + 1, true)?;
                return Ok(false);
            }
            let bare = !self.rest.starts_with('{');
            self.push(Token::LParen)?;
            self.latex.push('(');
            if bare {
                self.atom(depth + 1)?;
                self.power(depth + 1)?;
            } else {
                self.group(depth + 1, false)?;
            }
            self.latex.push(')');
            self.push(Token::RParen)?;
            return Ok(bare);
        }
        if word.len() > 1 && self.rest[word.len()..].trim_start().starts_with('(') {
            return Err(format!("未知函数 {word}，多个字母与括号相乘请显式写乘号"));
        }
        match self.first() {
            Some(b'0'..=b'9' | b'.') => {
                let start = self.rest;
                self.digits();
                if let Some(tail) = self.rest.strip_prefix('.') {
                    self.rest = tail;
                    self.digits();
                }
                let text = &start[..start.len() - self.rest.len()];
                let number = text
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("无效的数值字面量：{text}"))?;
                self.latex.push_str(text);
                self.push(Token::Number(number))
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let name = self.variable()?;
                self.push(Token::Ident(name))
            }
            Some(b'=') => Err("数学等式只支持一个等号".into()),
            Some(b'\\') => Err(format!(
                "不支持的数学命令：\\{}",
                command.unwrap_or_default()
            )),
            Some(_) => Err(format!(
                "不支持的数学符号：{}",
                self.rest.chars().next().unwrap()
            )),
            None => Err("数学等式缺少操作数".into()),
        }?;
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        DEFAULT_MATH_EXPRESSION, MAX_MATH_EXPRESSION_BYTES, MAX_MATH_EXPRESSION_DEPTH,
        MAX_MATH_EXPRESSION_INPUTS, MAX_MATH_EXPRESSION_NODES, MAX_MATH_IDENTIFIER_BYTES,
        MathExprType, MathExpression, MathValue, NodeTemplate, SignatureSlice,
        math_expression_signature,
    };

    fn check(source: &str, variables: &[(&str, f64)], expected: f64) -> MathExpression {
        let expr = MathExpression::parse(source).unwrap_or_else(|err| panic!("{source}: {err}"));
        assert_eq!(expr.source(), source);
        assert_eq!(expr.output_type(), MathExprType::Number);
        assert_eq!(expr.inputs().len(), variables.len());
        for (input, &(name, _)) in expr.inputs().iter().zip(variables) {
            assert_eq!(input.name, name);
            assert_eq!(input.data_type, MathExprType::Number);
        }
        let values: Vec<_> = variables
            .iter()
            .map(|&(_, v)| MathValue::Number(v))
            .collect();
        let mut steps = 0;
        let MathValue::Number(actual) = expr
            .eval_with_values(&values, || {
                steps += 1;
                Ok(())
            })
            .unwrap()
        else {
            panic!("{source}")
        };
        assert!((actual - expected).abs() < 1e-10, "{source}: {actual}");
        assert_eq!(steps, expr.node_count());
        let pins = expr.pin_definitions();
        let output = pins.last().unwrap();
        assert_eq!(output.id, "result");
        assert_eq!(output.label, expr.output_label());
        let recipe = math_expression_signature(source).unwrap();
        assert_eq!(pins, recipe.emit().unwrap());
        let upper = recipe
            .shape_upper(&|_: SignatureSlice<'_>| unreachable!())
            .unwrap();
        assert!(upper.pins >= pins.len() as u64);
        assert!(upper.inputs >= variables.len() as u64);
        assert_eq!(upper.outputs, 1);
        assert!(upper.id_bytes >= pins.iter().map(|pin| pin.id.len() as u64).sum());
        assert!(upper.label_bytes >= pins.iter().map(|pin| pin.label.len() as u64).sum());
        expr
    }

    #[test]
    fn quadratic_forms_preserve_output_role_and_order_inputs_by_slot() {
        let default = check(DEFAULT_MATH_EXPRESSION, &[("a", 1.), ("b", 2.)], 3.);
        assert_eq!(
            default.pin_definitions(),
            NodeTemplate::MathExpression.pins()
        );
        assert_eq!(default.output_label(), "y");
        let standard = check(
            " y = ax^2 + bx + c ",
            &[("x", 3.), ("a", 2.), ("b", 5.), ("c", 7.)],
            40.,
        );
        assert_eq!(standard.equation_latex(), Some("y=ax^{2}+bx+c"));
        check(
            "y=a(x-h)^2+k",
            &[("x", 3.), ("a", 2.), ("h", 1.), ("k", -3.)],
            5.,
        );
        let roots = check(
            "y=a(x-x_1)(x-x_2)",
            &[("x", 5.), ("a", 2.), ("x_1", 1.), ("x_2", 3.)],
            16.,
        );
        assert_eq!(roots.equation_latex(), Some("y=a(x-x_{1})(x-x_{2})"));
        let expr = check("v_{123456}=x_1+x_{1}+x", &[("x", 1.), ("x_1", 4.)], 9.);
        assert_eq!(expr.output_label(), "v_123456");
    }

    #[test]
    fn latex_groups_and_signs_follow_mathematical_precedence() {
        let expr = check(r"y=\frac{\sin x}{\sqrt{x}}", &[("x", 1.)], 1f64.sin());
        assert_eq!(
            expr.equation_latex(),
            Some(r"y=\frac{\mathrm{sin}(x)}{\sqrt{x}}")
        );
        check(r"y=2\cos\left(\pi\right)+\sin{\frac{\pi}{2}}", &[], -1.);
        check(
            r"z=2\cdot\sqrt{a^2+b^2}\times\frac{1+x}{2}",
            &[("x", 3.), ("a", 3.), ("b", 4.)],
            20.,
        );
        check(r"y=-2x^2+3^{-2}+(2x)^{1+1}", &[("x", 2.)], 8. + 1. / 9.);
        check(r"y=\frac{2}{3}^2+2^-3", &[], 4. / 9. + 0.125);
        check("y=sin(pi/2)+cos(0)+sqrt(4)", &[], 4.);
        check(
            "y=piano",
            &[("p", 1.), ("i", 2.), ("a", 3.), ("n", 4.), ("o", 5.)],
            120.,
        );
        let div_zero = MathExpression::parse(r"y=\frac{1}{0}").unwrap();
        assert!(div_zero.eval_with_values(&[], || Ok(())).is_err());
        assert!(
            expr.eval_with_values(&[MathValue::Number(1.)], || Err("budget".into()))
                .is_err()
        );
    }

    #[test]
    fn comparisons_and_legacy_identifiers_keep_program_semantics() {
        for source in ["a == b", "x >= 2", "x <= 1", "2 != x", "true ^ false"] {
            let expr = MathExpression::parse(source).unwrap();
            assert_eq!(expr.output_label(), "结果");
            assert_eq!(expr.equation_latex(), None);
            assert_eq!(expr.output_type(), MathExprType::Boolean);
        }
        check("ax + bx ** 2", &[("ax", 3.), ("bx", 4.)], 19.);
        check(
            &format!("{}{}", "x+".repeat(32), "v".repeat(64)),
            &[("x", 1.), (&"v".repeat(64), 1.)],
            33.,
        );
    }

    #[test]
    fn rejects_ambiguous_or_incomplete_equations() {
        for bad in [
            "a+b=2",
            "y(x)=x",
            "xy=x",
            "=x",
            "x=",
            "x=y=z",
            "x=z+x",
            "z_{1}=z_1",
            "y=x2",
            "y=x_{i}",
            "y=x_{}",
            "y=x^",
            "y=x^2^3",
            "y=1/2x",
            "y=1/-2x",
            r"y=\sin 2x",
            r"y=\sin",
            r"y=\sinx",
            r"y=\left(x)",
            r"y=(x\right)",
            r"y=\unknown{x}",
            r"y=\frac{x}",
            r"y=\frac{}{2}",
            r"y=\sqrt[3]{x}",
            "y=a==b",
            "y=foo(x)",
            "y=2.3.4",
            "y=(x=2)",
            "y=x**2",
            "y=x+好",
        ] {
            assert!(MathExpression::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bounds_notation_and_long_implicit_products() {
        let repeated = "x".repeat(MAX_MATH_EXPRESSION_NODES / 2);
        check(&format!("y={repeated}"), &[("x", 1.)], 1.);
        let depth = MAX_MATH_EXPRESSION_DEPTH + 1;
        let inputs = (0..=MAX_MATH_EXPRESSION_INPUTS)
            .map(|i| format!("x_{i}"))
            .collect::<Vec<_>>();
        for source in [
            format!("y={repeated}x"),
            format!("y={}", inputs.join("+")),
            format!("y={}x{}", "(".repeat(depth), ")".repeat(depth)),
            format!("y={}x", r"\sin ".repeat(depth)),
            format!("y=x_{}", "1".repeat(MAX_MATH_IDENTIFIER_BYTES)),
            format!("y=x{}", " ".repeat(MAX_MATH_EXPRESSION_BYTES)),
        ] {
            assert!(MathExpression::parse(&source).is_err(), "{source}");
        }
    }
    #[test]
    fn builtins_and_comma_arguments_work_in_equations() {
        check("y = abs(x)", &[("x", -3.5)], 3.5);
        check("y = min(a, b)", &[("a", 4.0), ("b", -2.0)], -2.0);
        check("y = max(a, b)", &[("a", 4.0), ("b", -2.0)], 4.0);
        check("y = clamp(x, -1, 1)", &[("x", 2.5)], 1.0);
        check("y = round(x)", &[("x", 2.6)], 3.0);
        check("y = floor(x)", &[("x", 2.6)], 2.0);
        check("y = ceil(x)", &[("x", 2.1)], 3.0);
        check("y = pow(x, 3)", &[("x", 2.0)], 8.0);
    }


    #[test]
    fn comparison_operators_work_in_equations() {
        let eval_eq = |source: &str, vars: &[(&str, f64)], expected: f64| {
            let expr = MathExpression::parse(source).unwrap_or_else(|e| panic!("{source}: {e}"));
            assert_eq!(expr.output_type(), MathExprType::Number);
            let values: Vec<_> = vars.iter().map(|&(_, v)| MathValue::Number(v)).collect();
            let MathValue::Number(actual) = expr.eval_with_values(&values, || Ok(())).unwrap() else {
                panic!("{source}");
            };
            assert!((actual - expected).abs() < 1e-10, "{source}: got {actual}, want {expected}");
        };
        eval_eq("y = select(abs(a) < 0.001, 1, a)", &[("a", 0.0)], 1.0);
        eval_eq("y = select(abs(a) < 0.001, 1, a)", &[("a", 2.5)], 2.5);
        eval_eq("y = select(a == 0, b, a)", &[("a", 0.0), ("b", 7.0)], 7.0);
        eval_eq("y = select(a >= b && b != 0, a, b)", &[("a", 5.0), ("b", 3.0)], 5.0);
        eval_eq("y = select(a <= b || a > 10, 1, 0)", &[("a", 12.0), ("b", 3.0)], 1.0);
    }
}
