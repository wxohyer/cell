//! One finite borrowed description for compile-time library data defaults.
//! Nominal addresses are stable library keys, never free Source or imported IDs.
use crate::*;
use blueprint_definition::{AuthorValue, PinType};
#[derive(Clone, Copy)]
pub enum StaticAuthorValue {
    Boolean(bool),
    Integer(i64),
    Number(f64),
    String(&'static str),
    Text(&'static str),
    Name(&'static str),
    Color([f32; 4]),
    Vector([f64; 3]),
    List {
        ty: &'static str,
        items: &'static [StaticAuthorValue],
    },
    Record {
        ty: &'static str,
        fields: &'static [(&'static str, StaticAuthorValue)],
    },
    TagEnum {
        ty: &'static str,
        variant: &'static str,
    },
}
pub(crate) const fn equal(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}
impl StaticAuthorValue {
    pub(crate) const fn checked_cost(self) -> (usize, usize, usize) {
        const fn walk(
            v: StaticAuthorValue,
            depth: usize,
            nodes: &mut usize,
            text: &mut usize,
        ) -> usize {
            assert!(depth <= 32, "static default exceeds depth 32");
            *nodes += 1;
            assert!(*nodes <= 16384, "static default exceeds node budget");
            let mut bytes = ::std::mem::size_of::<AuthorValue>();
            match v {
                StaticAuthorValue::Number(n) => {
                    assert!(n.is_finite(), "default number must be finite")
                }
                StaticAuthorValue::String(s)
                | StaticAuthorValue::Text(s)
                | StaticAuthorValue::Name(s) => {
                    assert!(s.len() <= 65536, "static default string exceeds 64KiB");
                    bytes += s.len();
                    *text += s.len();
                }
                StaticAuthorValue::Color(c) => {
                    let mut i = 0;
                    while i < 4 {
                        assert!(c[i].is_finite(), "default Color must be finite");
                        i += 1;
                    }
                }
                StaticAuthorValue::Vector(c) => {
                    let mut i = 0;
                    while i < 3 {
                        assert!(c[i].is_finite(), "default Vector must be finite");
                        i += 1;
                    }
                }
                StaticAuthorValue::List { ty, items } => {
                    assert!(
                        blueprint_definition::function_library::stable_key_valid(ty),
                        "default type key invalid"
                    );
                    assert!(items.len() <= 4096, "default List exceeds 4096");
                    let mut i = 0;
                    while i < items.len() {
                        bytes += walk(items[i], depth + 1, nodes, text);
                        assert!(
                            bytes <= 1024 * 1024,
                            "static default exceeds copy byte budget"
                        );
                        i += 1;
                    }
                }
                StaticAuthorValue::Record { ty, fields } => {
                    assert!(
                        blueprint_definition::function_library::stable_key_valid(ty),
                        "default type key invalid"
                    );
                    assert!(fields.len() <= 256, "default Record exceeds 256");
                    let mut i = 0;
                    while i < fields.len() {
                        assert!(
                            blueprint_definition::function_library::stable_key_valid(fields[i].0),
                            "default field key invalid"
                        );
                        let mut j = 0;
                        while j < i {
                            assert!(
                                !equal(fields[i].0, fields[j].0),
                                "duplicate default field key"
                            );
                            j += 1;
                        }
                        bytes += 2048
                            + ::std::mem::size_of::<blueprint_definition::FieldId>()
                            + walk(fields[i].1, depth + 1, nodes, text);
                        assert!(
                            bytes <= 1024 * 1024,
                            "static default exceeds copy byte budget"
                        );
                        i += 1;
                    }
                }
                StaticAuthorValue::TagEnum { ty, variant } => {
                    assert!(
                        blueprint_definition::function_library::stable_key_valid(ty)
                            && blueprint_definition::function_library::stable_key_valid(variant),
                        "default Enum key invalid"
                    );
                }
                _ => {}
            }
            assert!(
                bytes <= 1024 * 1024,
                "static default exceeds copy byte budget"
            );
            bytes
        }
        let mut nodes = 0;
        let mut text = 0;
        let bytes = walk(self, 0, &mut nodes, &mut text);
        (bytes + 256, nodes, text)
    }
    pub(crate) fn copy_plan(self) -> NodeResult<(usize, usize, usize)> {
        fn dry(
            v: StaticAuthorValue,
            depth: usize,
            nodes: &mut usize,
            text: &mut usize,
        ) -> NodeResult<usize> {
            *nodes = nodes
                .checked_add(1)
                .filter(|n| *n <= 16384)
                .ok_or_else(|| {
                    NodeError::sdk(
                        NodeErrorKind::BudgetExceeded,
                        "static default node budget exceeded",
                    )
                })?;
            if depth > 32 {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "static default depth exceeded",
                ));
            }
            let mut bytes = ::std::mem::size_of::<AuthorValue>();
            let key = |s: &str| {
                if stable_key_valid(s) {
                    Ok(())
                } else {
                    Err(NodeError::invalid_contract(
                        "invalid static default stable key",
                    ))
                }
            };
            match v {
                StaticAuthorValue::Number(n) if !n.is_finite() => {
                    return Err(NodeError::invalid_contract(
                        "static default number must be finite",
                    ));
                }
                StaticAuthorValue::Color(c) if c.iter().any(|n| !n.is_finite()) => {
                    return Err(NodeError::invalid_contract(
                        "static default Color must be finite",
                    ));
                }
                StaticAuthorValue::Vector(c) if c.iter().any(|n| !n.is_finite()) => {
                    return Err(NodeError::invalid_contract(
                        "static default Vector must be finite",
                    ));
                }
                StaticAuthorValue::String(s)
                | StaticAuthorValue::Text(s)
                | StaticAuthorValue::Name(s) => {
                    if s.len() > 65536 {
                        return Err(NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "static default string exceeded",
                        ));
                    }
                    bytes += s.len();
                    *text = text.checked_add(s.len()).ok_or_else(|| {
                        NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "static default text overflow",
                        )
                    })?;
                }
                StaticAuthorValue::List { ty, items } => {
                    key(ty)?;
                    if items.len() > 4096 {
                        return Err(NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "static default List exceeded",
                        ));
                    }
                    for item in items {
                        bytes = bytes
                            .checked_add(dry(*item, depth + 1, nodes, text)?)
                            .ok_or_else(|| {
                                NodeError::sdk(
                                    NodeErrorKind::BudgetExceeded,
                                    "static default byte overflow",
                                )
                            })?;
                        if bytes > 1024 * 1024 {
                            return Err(NodeError::sdk(
                                NodeErrorKind::BudgetExceeded,
                                "static default byte budget exceeded",
                            ));
                        }
                    }
                }
                StaticAuthorValue::Record { ty, fields } => {
                    key(ty)?;
                    if fields.len() > 256 {
                        return Err(NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "static default Record exceeded",
                        ));
                    }
                    for (i, (name, item)) in fields.iter().enumerate() {
                        key(name)?;
                        if fields[..i].iter().any(|(other, _)| name == other) {
                            return Err(NodeError::invalid_contract(
                                "duplicate static default field",
                            ));
                        }
                        bytes = bytes
                            .checked_add(
                                2048 + ::std::mem::size_of::<blueprint_definition::FieldId>(),
                            )
                            .ok_or_else(|| {
                                NodeError::sdk(
                                    NodeErrorKind::BudgetExceeded,
                                    "static default byte overflow",
                                )
                            })?;
                        bytes = bytes
                            .checked_add(dry(*item, depth + 1, nodes, text)?)
                            .ok_or_else(|| {
                                NodeError::sdk(
                                    NodeErrorKind::BudgetExceeded,
                                    "static default byte overflow",
                                )
                            })?;
                        if bytes > 1024 * 1024 {
                            return Err(NodeError::sdk(
                                NodeErrorKind::BudgetExceeded,
                                "static default byte budget exceeded",
                            ));
                        }
                    }
                }
                StaticAuthorValue::TagEnum { ty, variant } => {
                    key(ty)?;
                    key(variant)?;
                }
                _ => {}
            }
            if bytes > 1024 * 1024 {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "static default byte budget exceeded",
                ));
            }
            Ok(bytes)
        }
        let mut nodes = 0;
        let mut text = 0;
        let bytes = dry(self, 0, &mut nodes, &mut text)?;
        Ok((bytes + 256, nodes, text))
    }
    /// IDs use the Definition helpers after a complete finite copy plan passes.
    pub fn resolve(self, namespace: CellId) -> NodeResult<AuthorValue> {
        self.copy_plan()?;
        fn build(v: StaticAuthorValue, ns: CellId) -> NodeResult<AuthorValue> {
            Ok(match v {
                StaticAuthorValue::Boolean(v) => AuthorValue::Boolean(v),
                StaticAuthorValue::Integer(v) => AuthorValue::Integer(v),
                StaticAuthorValue::Number(v) => AuthorValue::Number(if v == 0.0 { 0.0 } else { v }),
                StaticAuthorValue::String(v) => AuthorValue::String(v.into()),
                StaticAuthorValue::Text(v) => AuthorValue::Text(v.into()),
                StaticAuthorValue::Name(v) => AuthorValue::Name(v.into()),
                StaticAuthorValue::Color(mut v) => {
                    for n in &mut v {
                        if *n == 0.0 {
                            *n = 0.0;
                        }
                    }
                    AuthorValue::Color(v)
                }
                StaticAuthorValue::Vector(mut v) => {
                    for n in &mut v {
                        if *n == 0.0 {
                            *n = 0.0;
                        }
                    }
                    AuthorValue::Vector(v)
                }
                StaticAuthorValue::List { ty, items } => AuthorValue::Array {
                    ty: PinType::NamedType(
                        derive_type_id(ns, ty)
                            .map_err(|e| NodeError::invalid_contract(e.to_string()))?,
                    ),
                    items: {
                        let mut out = Vec::with_capacity(items.len());
                        for v in items {
                            out.push(build(*v, ns)?);
                        }
                        out
                    },
                },
                StaticAuthorValue::Record { ty, fields } => AuthorValue::Struct {
                    ty: PinType::NamedType(
                        derive_type_id(ns, ty)
                            .map_err(|e| NodeError::invalid_contract(e.to_string()))?,
                    ),
                    fields: fields
                        .iter()
                        .map(|(key, v)| {
                            Ok((
                                derive_type_field_id(ns, ty, key)
                                    .map_err(|e| NodeError::invalid_contract(e.to_string()))?,
                                build(*v, ns)?,
                            ))
                        })
                        .collect::<NodeResult<_>>()?,
                },
                StaticAuthorValue::TagEnum { ty, variant } => AuthorValue::Enum {
                    ty: PinType::NamedType(
                        derive_type_id(ns, ty)
                            .map_err(|e| NodeError::invalid_contract(e.to_string()))?,
                    ),
                    variant: derive_type_variant_id(ns, ty, variant)
                        .map_err(|e| NodeError::invalid_contract(e.to_string()))?,
                },
            })
        }
        build(self, namespace)
    }
}
