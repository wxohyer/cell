//! Finite degree-two polynomial analysis, independent of UI and teaching policy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Polynomial2 {
    pub a: f64,
    pub b: f64,
    pub c: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RealRoots {
    None,
    One(f64),
    Two(f64, f64),
    All,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolynomialForm {
    General,
    Vertex,
    Factored,
}
impl Polynomial2 {
    pub fn new(a: f64, b: f64, c: f64) -> Result<Self, &'static str> {
        if ![a, b, c].iter().all(|v| v.is_finite()) {
            return Err("polynomial coefficients must be finite");
        }
        Ok(Self { a, b, c })
    }
    pub fn evaluate(self, x: f64) -> Option<f64> {
        let y = self.a.mul_add(x, self.b).mul_add(x, self.c);
        y.is_finite().then_some(y)
    }
    pub fn from_form(form: PolynomialForm, a: f64, p: f64, q: f64) -> Result<Self, &'static str> {
        let (b, c) = match form {
            PolynomialForm::General => (p, q),
            PolynomialForm::Vertex => (-2. * a * p, a.mul_add(p * p, q)),
            PolynomialForm::Factored => (-a * (p + q), a * p * q),
        };
        Self::new(a, b, c)
    }
    pub fn vertex(self) -> Option<(f64, f64)> {
        if self.a == 0. {
            return None;
        }
        let x = (-0.5 * self.b) / self.a;
        let y = (0.5 * self.b).mul_add(x, self.c);
        (x.is_finite() && y.is_finite()).then_some((x, y))
    }
    /// A scale-normalized discriminant avoids overflow before sign classification.
    /// The compensation preserves small differences of the two products.
    pub fn normalized_discriminant(self) -> Option<f64> {
        if self.a == 0. {
            return None;
        }
        let scale = self.a.abs().max(self.b.abs()).max(self.c.abs());
        let (a, b, c) = (self.a / scale, self.b / scale, self.c / scale);
        let ac = 4. * a * c;
        let delta = b.mul_add(b, -ac) + (-4. * a).mul_add(c, ac);
        delta.is_finite().then_some(delta)
    }
    pub fn discriminant(self) -> Option<f64> {
        let d = self.normalized_discriminant()?;
        let scale = self.a.abs().max(self.b.abs()).max(self.c.abs());
        let value = (d * scale) * scale;
        value.is_finite().then_some(value)
    }
    pub fn roots(self) -> Result<RealRoots, &'static str> {
        if self.a == 0. {
            if self.b == 0. {
                return Ok(if self.c == 0. {
                    RealRoots::All
                } else {
                    RealRoots::None
                });
            }
            let x = -self.c / self.b;
            return if x.is_finite() {
                Ok(RealRoots::One(x))
            } else {
                Err("linear root is outside finite range")
            };
        }
        let scale = self.a.abs().max(self.b.abs()).max(self.c.abs());
        let (a, b, c) = (self.a / scale, self.b / scale, self.c / scale);
        let delta = self
            .normalized_discriminant()
            .ok_or("discriminant is not finite")?;
        if delta < 0. {
            return Ok(RealRoots::None);
        }
        if delta == 0. {
            let x = (-0.5 * b) / a;
            return if x.is_finite() {
                Ok(RealRoots::One(x))
            } else {
                Err("root is outside finite range")
            };
        }
        let q = -0.5 * (b + delta.sqrt().copysign(b));
        let (first, second) = (q / a, c / q);
        if ![first, second].iter().all(|v| v.is_finite()) {
            return Err("roots are outside finite range");
        }
        Ok(RealRoots::Two(first.min(second), first.max(second)))
    }
    pub fn to_form(self, form: PolynomialForm) -> Result<(f64, f64), &'static str> {
        let pair = match form {
            PolynomialForm::General => (self.b, self.c),
            PolynomialForm::Vertex => self
                .vertex()
                .ok_or("a nonzero quadratic coefficient is required")?,
            PolynomialForm::Factored => {
                if self.a == 0. {
                    return Err("factored quadratic form requires nonzero a");
                }
                match self.roots()? {
                    RealRoots::Two(x, y) => (x, y),
                    RealRoots::One(x) => (x, x),
                    _ => return Err("no real-root factored quadratic representation"),
                }
            }
        };
        let candidate = Self::from_form(form, self.a, pair.0, pair.1)?;
        let probes = [-10., -2., -1., 0., 1., 2., 10.];
        for x in probes.into_iter().chain(self.vertex().map(|v| v.0)) {
            let actual = match form {
                PolynomialForm::General => candidate.evaluate(x),
                PolynomialForm::Vertex => {
                    let y = self.a * (x - pair.0).powi(2) + pair.1;
                    y.is_finite().then_some(y)
                }
                PolynomialForm::Factored => {
                    let y = self.a * (x - pair.0) * (x - pair.1);
                    y.is_finite().then_some(y)
                }
            }
            .ok_or("representation overflows at a comparison point")?;
            let expected = self
                .evaluate(x)
                .ok_or("polynomial overflows at a comparison point")?;
            if (actual - expected).abs() > 1e-9 * expected.abs().max(1.) {
                return Err("representation loses numerical precision");
            }
        }
        Ok(pair)
    }
}
