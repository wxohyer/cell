//! Pure polynomial analysis. The lesson owns state, controls and teaching flow.
use cell_blueprint_function::*;
use math::polynomial::{Polynomial2, PolynomialForm, RealRoots};
use std::sync::OnceLock;
fn form(code: i64) -> Option<PolynomialForm> {
    match code {
        0 => Some(PolynomialForm::General),
        1 => Some(PolynomialForm::Vertex),
        2 => Some(PolynomialForm::Factored),
        _ => None,
    }
}
#[blueprint_function(id="coefficients",version="1.0.0",name="二次表达式转系数",category="数学/多项式",pure,call="function",deterministic,
 inputs(form_code(id="form",default=0),a(id="a",default=1.0),p(id="p",default=-2.0),q(id="q",default=-3.0)),outputs(b(id="b"),c(id="c"),valid(id="valid")))]
fn coefficients(form_code: i64, a: f64, p: f64, q: f64) -> (f64, f64, bool) {
    if let Some(form) = form(form_code)
        && let Ok(poly) = Polynomial2::from_form(form, a, p, q)
    {
        return (poly.b, poly.c, true);
    }
    (0., 0., false)
}
#[blueprint_function(id="representation",version="1.0.0",name="系数转等价表达式",category="数学/多项式",pure,call="function",deterministic,
 inputs(form_code(id="form",default=0),a(id="a",default=1.0),b(id="b",default=-2.0),c(id="c",default=-3.0)),outputs(p(id="p"),q(id="q"),valid(id="valid")))]
fn representation(form_code: i64, a: f64, b: f64, c: f64) -> (f64, f64, bool) {
    if let Some(form) = form(form_code)
        && let Ok(poly) = Polynomial2::new(a, b, c)
        && let Ok((p, q)) = poly.to_form(form)
    {
        return (p, q, true);
    }
    (0., 0., false)
}
#[blueprint_function(id="vertex",version="1.0.0",name="二次函数顶点",category="数学/多项式",pure,call="function",deterministic,
 inputs(a(id="a",default=1.0),b(id="b",default=-2.0),c(id="c",default=-3.0)),outputs(x(id="x"),y(id="y"),valid(id="valid")))]
fn vertex(a: f64, b: f64, c: f64) -> (f64, f64, bool) {
    if let Ok(poly) = Polynomial2::new(a, b, c)
        && let Some((x, y)) = poly.vertex()
    {
        return (x, y, true);
    }
    (0., 0., false)
}
#[blueprint_function(id="roots",version="1.0.0",name="实根与退化分类",category="数学/多项式",pure,call="function",deterministic,
 inputs(a(id="a",default=1.0),b(id="b",default=-2.0),c(id="c",default=-3.0)),outputs(first(id="first"),second(id="second"),count(id="count")))]
fn roots(a: f64, b: f64, c: f64) -> (f64, f64, i64) {
    match Polynomial2::new(a, b, c).and_then(|p| p.roots()) {
        Ok(RealRoots::None) => (0., 0., 0),
        Ok(RealRoots::One(x)) => (x, x, 1),
        Ok(RealRoots::Two(x, y)) => (x, y, 2),
        Ok(RealRoots::All) => (0., 0., -1),
        Err(_) => (0., 0., -2),
    }
}
fn scalar(value: f64) -> String {
    if value == 0. {
        return "0".into();
    }
    if value.abs() < 1e-6 || value.abs() >= 1e9 {
        return format!("{value:.6e}");
    }
    let value = format!("{value:.6}");
    value.trim_end_matches('0').trim_end_matches('.').into()
}
#[blueprint_function(id="latex",version="1.0.0",name="多项式 LaTeX",category="数学/多项式",pure,call="function",deterministic,
 inputs(form_code(id="form",default=0),a(id="a",default=1.0),p(id="p",default=-2.0),q(id="q",default=-3.0)),outputs(result(id="result",max_bytes=2048)))]
fn latex(form_code: i64, a: f64, p: f64, q: f64) -> String {
    fn math_scalar(value: f64) -> String {
        let value = scalar(value);
        if let Some((mantissa, exponent)) = value.split_once('e') {
            format!(
                "{mantissa}\\times10^{{{}}}",
                exponent.parse::<i32>().unwrap()
            )
        } else {
            value
        }
    }
    let (a, p, q) = (math_scalar(a), math_scalar(p), math_scalar(q));
    match form(form_code) {
        Some(PolynomialForm::General) => format!("y=({a})x^2+({p})x+({q})"),
        Some(PolynomialForm::Vertex) => format!("y=({a})(x-({p}))^2+({q})"),
        Some(PolynomialForm::Factored) => format!("y=({a})(x-({p}))(x-({q}))"),
        None => "\\text{Unknown form}".into(),
    }
}
#[blueprint_function(id="describe",version="1.0.0",name="多项式性质文本",category="数学/多项式",pure,call="function",deterministic,
 inputs(a(id="a",default=1.0),b(id="b",default=-2.0),c(id="c",default=-3.0)),outputs(result(id="result",max_bytes=4096)))]
fn describe(a: f64, b: f64, c: f64) -> String {
    let Ok(poly) = Polynomial2::new(a, b, c) else {
        return "系数必须有限".into();
    };
    let root = match poly.roots() {
        Ok(RealRoots::None) => "无实根".into(),
        Ok(RealRoots::One(x)) => format!("实根 x = {}", scalar(x)),
        Ok(RealRoots::Two(x, y)) => format!("实根 x₁ = {}，x₂ = {}", scalar(x), scalar(y)),
        Ok(RealRoots::All) => "零点为全体实数".into(),
        Err(_) => "根超出有限数值范围".into(),
    };
    if a == 0. {
        return format!(
            "退化为{}；二次顶点、二次判别式不适用。\n{root}\ny 轴截距：{}",
            if b == 0. { "常函数" } else { "一次函数" },
            scalar(c)
        );
    }
    let vertex = match poly.vertex() {
        Some((h, k)) => format!(
            "顶点 ({}, {})；对称轴 x = {}\n{}值 {}；值域 y {} {}",
            scalar(h),
            scalar(k),
            scalar(h),
            if a > 0. { "最小" } else { "最大" },
            scalar(k),
            if a > 0. { "≥" } else { "≤" },
            scalar(k)
        ),
        None => "顶点超出有限数值范围".into(),
    };
    let delta = poly
        .discriminant()
        .map(scalar)
        .unwrap_or_else(|| "超出有限数值范围".into());
    let near = poly.normalized_discriminant().is_some_and(|d| {
        let scale = a.abs().max(b.abs()).max(c.abs());
        let (aa, bb, cc) = (a / scale, b / scale, c / scale);
        let magnitude = bb * bb + (4. * aa * cc).abs();
        d != 0. && d.abs() < 64. * f64::EPSILON * magnitude
    });
    format!(
        "{}开口\n{vertex}\nΔ = {delta}{}\n{root}\ny 轴截距：{}",
        if a > 0. { "向上" } else { "向下" },
        if near {
            "（接近相切，数值近似）"
        } else {
            ""
        },
        scalar(c)
    )
}
blueprint_library! {id:"org.cell.polynomial",namespace:"ca87f206-9f77-4dd1-bf6a-8b438defc256",version:"1.0.0",name:"Cell 多项式",functions:[coefficients,representation,vertex,roots,latex,describe]}
pub fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(
            "cell-polynomial-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .expect("trusted polynomial contract")
    })
}
