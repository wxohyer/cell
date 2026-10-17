use std::collections::BTreeSet;

use proc_macro2::Span;
use syn::{
    Expr, ExprLit, ExprUnary, Ident, Lit, LitStr, Meta, Path, Token, UnOp,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    spanned::Spanned,
};

type Result<T> = syn::Result<T>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    Compute,
    Query,
    Write,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    Function,
    Task,
}

pub(crate) struct FunctionArgs {
    pub id: LitStr,
    pub version: LitStr,
    pub name: Option<LitStr>,
    pub category: Option<LitStr>,
    pub effect: Effect,
    pub call: Call,
    pub host_reads: bool,
    pub deterministic: bool,
    pub buffer: bool,
    pub typed: bool,
    pub observations: bool,
    pub host_context: Option<LitStr>,
    pub inputs: Vec<Field>,
    pub parameters: Vec<Field>,
    pub outputs: Vec<Field>,
    pub capabilities: Vec<LitStr>,
    pub errors: Vec<ErrorSpec>,
}

pub(crate) struct Field {
    pub binding: Ident,
    pub id: LitStr,
    pub name: Option<LitStr>,
    pub default: Option<ScalarLiteral>,
    pub default_value: Option<syn::Path>,
    pub min: Option<ScalarLiteral>,
    pub max: Option<ScalarLiteral>,
    pub max_bytes: Option<u32>,
}

pub(crate) struct ErrorSpec {
    pub id: LitStr,
    pub name: LitStr,
    pub description: LitStr,
}

#[derive(Clone)]
pub(crate) struct ScalarLiteral {
    pub expression: Expr,
    pub value: LiteralValue,
}

#[derive(Clone)]
pub(crate) enum LiteralValue {
    Boolean,
    Integer(i64),
    Number(f64),
    String(String),
}

pub(crate) struct LibraryArgs {
    pub id: LitStr,
    pub namespace: LitStr,
    pub version: LitStr,
    pub name: Option<LitStr>,
    pub description: Option<LitStr>,
    pub category: Option<LitStr>,
    pub functions: Vec<Path>,
    pub guest: bool,
    pub buffer_profile: bool,
    pub typed_profile: bool,
    pub host_task_profile: bool,
    pub public_number_profile: bool,
    pub animator_profile: bool,
    pub types: Vec<Path>,
}

fn metas(input: ParseStream<'_>) -> Result<Punctuated<Meta, Token![,]>> {
    Punctuated::parse_terminated(input)
}

fn option_name(meta: &Meta) -> Result<String> {
    meta.path()
        .get_ident()
        .map(ToString::to_string)
        .ok_or_else(|| syn::Error::new_spanned(meta.path(), "expected an option name"))
}

fn unique(seen: &mut BTreeSet<String>, name: &str, span: Span) -> Result<()> {
    if !seen.insert(name.to_owned()) {
        return Err(syn::Error::new(span, format!("duplicate option `{name}`")));
    }
    Ok(())
}

fn string(meta: &Meta) -> Result<LitStr> {
    if let Meta::NameValue(value) = meta
        && let Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) = &value.value
    {
        return Ok(text.clone());
    }
    Err(syn::Error::new_spanned(meta, "expected a string literal"))
}

fn flag(meta: &Meta) -> Result<()> {
    if matches!(meta, Meta::Path(_)) {
        Ok(())
    } else {
        Err(syn::Error::new_spanned(meta, "expected a bare flag"))
    }
}

fn list(meta: &Meta) -> Result<Vec<Meta>> {
    if let Meta::List(list) = meta {
        Ok(list.parse_args_with(metas)?.into_iter().collect())
    } else {
        Err(syn::Error::new_spanned(
            meta,
            "expected parenthesized options",
        ))
    }
}

fn required<T>(value: Option<T>, field: &str) -> Result<T> {
    value.ok_or_else(|| syn::Error::new(Span::call_site(), format!("missing required `{field}`")))
}

pub(crate) fn key(value: &LitStr) -> Result<()> {
    let text = value.value();
    if text.len() > 64
        || !text.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        || !text
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_-".contains(&c))
    {
        return Err(syn::Error::new(
            value.span(),
            "expected stable key [a-z][a-z0-9_-]{0,63}",
        ));
    }
    Ok(())
}

fn dotted(value: &LitStr) -> Result<()> {
    let text = value.value();
    if text.len() > 128 || !text.contains('.') {
        return Err(syn::Error::new(
            value.span(),
            "expected dotted namespace at most 128 bytes",
        ));
    }
    for part in text.split('.') {
        key(&LitStr::new(part, value.span()))?;
    }
    Ok(())
}

fn version(value: &LitStr) -> Result<()> {
    let text = value.value();
    let parts: Vec<_> = text.split('.').collect();
    if text.len() > 64
        || parts.len() != 3
        || parts.iter().any(|part| {
            part.is_empty()
                || (part.len() > 1 && part.starts_with('0'))
                || !part.bytes().all(|c| c.is_ascii_digit())
                || part.parse::<u64>().is_err()
        })
    {
        return Err(syn::Error::new(
            value.span(),
            "expected exact major.minor.patch without leading zeros",
        ));
    }
    Ok(())
}

pub(crate) fn label(value: &LitStr) -> Result<()> {
    if value.value().trim().is_empty() || value.value().len() > 1024 {
        return Err(syn::Error::new(
            value.span(),
            "label must be nonempty and at most 1024 UTF-8 bytes",
        ));
    }
    Ok(())
}

impl Parse for FunctionArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut seen = BTreeSet::new();
        let (mut id, mut ver, mut name, mut category) = (None, None, None, None);
        let (mut purity, mut call, mut reads) = (None, None, None);
        let mut deterministic = false;
        let mut buffer = false;
        let mut typed = false;
        let mut observations = false;
        let mut host_context = None;
        let (mut inputs, mut parameters, mut outputs) = (vec![], vec![], vec![]);
        let (mut capabilities, mut errors) = (vec![], vec![]);
        for meta in metas(input)? {
            let option = option_name(&meta)?;
            unique(&mut seen, &option, meta.span())?;
            match option.as_str() {
                "id" => {
                    let value = string(&meta)?;
                    key(&value)?;
                    id = Some(value);
                }
                "version" => {
                    let value = string(&meta)?;
                    version(&value)?;
                    ver = Some(value);
                }
                "name" => {
                    let value = string(&meta)?;
                    label(&value)?;
                    name = Some(value);
                }
                "category" => {
                    let value = string(&meta)?;
                    label(&value)?;
                    category = Some(value);
                }
                "pure" | "impure" => {
                    flag(&meta)?;
                    if purity.replace(option == "pure").is_some() {
                        return Err(syn::Error::new_spanned(
                            meta,
                            "pure and impure are mutually exclusive",
                        ));
                    }
                }
                "call" => {
                    let value = string(&meta)?;
                    call = Some(match value.value().as_str() {
                        "function" => Call::Function,
                        "task" => Call::Task,
                        _ => {
                            return Err(syn::Error::new(
                                value.span(),
                                "call must be function or task",
                            ));
                        }
                    });
                }
                "reads" => {
                    let value = string(&meta)?;
                    reads = Some(match value.value().as_str() {
                        "inputs" => false,
                        "host" => true,
                        _ => {
                            return Err(syn::Error::new(
                                value.span(),
                                "reads must be inputs or host",
                            ));
                        }
                    });
                }
                "host_context" => {
                    let value = string(&meta)?;
                    if !matches!(
                        value.value().as_str(),
                        "ui_widget" | "animator" | "ui_public_property_number"
                    ) {
                        return Err(syn::Error::new_spanned(
                            value,
                            "host_context must be the explicit ui_widget or animator context",
                        ));
                    }
                    host_context = Some(value);
                }
                "observations" => {
                    if let Meta::NameValue(value) = &meta
                        && let Expr::Lit(ExprLit {
                            lit: Lit::Bool(value),
                            ..
                        }) = &value.value
                    {
                        observations = value.value;
                    } else {
                        return Err(syn::Error::new_spanned(
                            meta,
                            "observations requires explicit true or false",
                        ));
                    }
                }
                "typed" => {
                    if let Meta::NameValue(value) = &meta
                        && let Expr::Lit(ExprLit {
                            lit: Lit::Bool(value),
                            ..
                        }) = &value.value
                    {
                        typed = value.value;
                    } else {
                        return Err(syn::Error::new_spanned(
                            meta,
                            "typed requires explicit true or false",
                        ));
                    }
                }
                "buffer" => {
                    if let Meta::NameValue(value) = &meta
                        && let Expr::Lit(ExprLit {
                            lit: Lit::Bool(value),
                            ..
                        }) = &value.value
                    {
                        buffer = value.value;
                    } else {
                        return Err(syn::Error::new_spanned(
                            meta,
                            "buffer requires explicit true or false",
                        ));
                    }
                }
                "deterministic" => {
                    flag(&meta)?;
                    deterministic = true;
                }
                "inputs" => inputs = fields(&meta, false)?,
                "parameters" => parameters = fields(&meta, false)?,
                "outputs" => outputs = fields(&meta, true)?,
                "capabilities" => {
                    let Meta::List(values) = &meta else {
                        return Err(syn::Error::new_spanned(meta, "expected capabilities(...)"));
                    };
                    let mut declared = BTreeSet::new();
                    for value in
                        values.parse_args_with(Punctuated::<LitStr, Token![,]>::parse_terminated)?
                    {
                        dotted(&value)?;
                        unique(&mut declared, &value.value(), value.span())?;
                        capabilities.push(value);
                    }
                }
                "errors" => errors = parse_errors(&meta)?,
                _ => {
                    return Err(syn::Error::new_spanned(
                        meta,
                        format!("unknown blueprint option `{option}`"),
                    ));
                }
            }
        }
        let pure = required(purity, "pure or impure")?;
        let call = required(call, "call")?;
        let host_reads = reads.unwrap_or(false);
        let effect = if !pure {
            Effect::Write
        } else if host_reads {
            Effect::Query
        } else {
            Effect::Compute
        };
        if effect == Effect::Compute && call == Call::Function && !deterministic {
            return Err(syn::Error::new(
                Span::call_site(),
                "compute Function must declare deterministic",
            ));
        }
        if effect != Effect::Compute && deterministic {
            return Err(syn::Error::new(
                Span::call_site(),
                "host query and write functions cannot declare deterministic",
            ));
        }
        if effect != Effect::Compute && capabilities.is_empty() {
            return Err(syn::Error::new(
                Span::call_site(),
                "query and write functions require explicit capabilities",
            ));
        }
        if effect == Effect::Compute && call == Call::Function && !capabilities.is_empty() {
            return Err(syn::Error::new(
                Span::call_site(),
                "compute Function cannot request host capabilities",
            ));
        }
        let public_writer = host_context.as_ref().is_some_and(|s: &LitStr| {
            matches!(s.value().as_str(), "ui_public_property_number" | "animator")
        }) && call == Call::Task
            && effect == Effect::Write;
        if call == Call::Task && effect != Effect::Compute && !public_writer {
            return Err(syn::Error::new(
                Span::call_site(),
                "M1 only generates compute Task descriptors; host tasks need a later executor",
            ));
        }
        if host_context.is_some()
            && !public_writer
            && (buffer
                || typed
                || observations
                || !host_reads
                || call != Call::Function
                || effect == Effect::Compute)
        {
            return Err(syn::Error::new(
                Span::call_site(),
                "host_context requires a scalar Query/Write Function with reads=host",
            ));
        }
        if public_writer && (buffer || typed || observations || host_reads) {
            return Err(syn::Error::new(
                Span::call_site(),
                "public writer requires owned Task context without borrowed reads or other adapters",
            ));
        }
        if observations
            && (buffer
                || typed
                || host_reads
                || effect != Effect::Compute
                || call != Call::Task
                || capabilities.iter().any(|v| {
                    !matches!(
                        v.value().as_str(),
                        "cell.diagnostic.log" | "cell.diagnostic.progress" | "cell.host.progress"
                    )
                }))
        {
            return Err(syn::Error::new(
                Span::call_site(),
                "observations requires scalar compute Task and only diagnostic capabilities",
            ));
        }
        if buffer
            && (effect != Effect::Compute
                || call != Call::Task
                || host_reads
                || !capabilities.is_empty())
        {
            return Err(syn::Error::new(
                Span::call_site(),
                "buffer context requires host-free Compute Task",
            ));
        }
        if typed && (buffer || effect != Effect::Compute || host_reads || !capabilities.is_empty())
        {
            return Err(syn::Error::new(
                Span::call_site(),
                "typed adapter requires host-free compute and cannot mix buffer context",
            ));
        }
        if !typed
            && inputs
                .iter()
                .chain(&parameters)
                .chain(&outputs)
                .any(|f| f.default_value.is_some())
        {
            return Err(syn::Error::new(
                Span::call_site(),
                "default_value requires the typed adapter",
            ));
        }
        let mut keys = BTreeSet::new();
        for field in inputs.iter().chain(&parameters).chain(&outputs) {
            unique(&mut keys, &field.id.value(), field.id.span())?;
        }
        Ok(Self {
            id: required(id, "id")?,
            version: required(ver, "version")?,
            name,
            category,
            effect,
            call,
            host_reads,
            deterministic,
            buffer,
            typed,
            observations,
            host_context,
            inputs,
            parameters,
            outputs,
            capabilities,
            errors,
        })
    }
}

pub(crate) fn fields(meta: &Meta, output: bool) -> Result<Vec<Field>> {
    let mut fields = vec![];
    let mut bindings = BTreeSet::new();
    for entry in list(meta)? {
        let binding = entry
            .path()
            .get_ident()
            .cloned()
            .ok_or_else(|| syn::Error::new_spanned(&entry, "expected a field binding name"))?;
        unique(&mut bindings, &binding.to_string(), binding.span())?;
        let (mut id, mut name, mut default, mut min, mut max, mut max_bytes) =
            (None, None, None, None, None, None);
        let mut default_value = None;
        let mut seen = BTreeSet::new();
        for item in list(&entry)? {
            let option = option_name(&item)?;
            unique(&mut seen, &option, item.span())?;
            match option.as_str() {
                "id" => {
                    let value = string(&item)?;
                    key(&value)?;
                    id = Some(value);
                }
                "name" => {
                    let value = string(&item)?;
                    label(&value)?;
                    name = Some(value);
                }
                "default" if !output => default = Some(ScalarLiteral::from_meta(&item)?),
                "default" => {
                    return Err(syn::Error::new_spanned(
                        item,
                        "output ports cannot declare defaults",
                    ));
                }
                "default_value" if !output => {
                    let Meta::NameValue(pair) = &item else {
                        return Err(syn::Error::new_spanned(
                            &item,
                            "default_value requires a static constant path",
                        ));
                    };
                    let Expr::Path(path) = &pair.value else {
                        return Err(syn::Error::new_spanned(
                            &item,
                            "default_value requires a static constant path",
                        ));
                    };
                    if path.qself.is_some() {
                        return Err(syn::Error::new_spanned(
                            &item,
                            "default_value requires an explicit constant path",
                        ));
                    }
                    default_value = Some(path.path.clone());
                }
                "default_value" => {
                    return Err(syn::Error::new_spanned(
                        &item,
                        "output ports cannot declare defaults",
                    ));
                }
                "min" => min = Some(ScalarLiteral::from_meta(&item)?.numeric()?),
                "max" => max = Some(ScalarLiteral::from_meta(&item)?.numeric()?),
                "max_bytes" => {
                    let value = ScalarLiteral::from_meta(&item)?;
                    let LiteralValue::Integer(value) = value.value else {
                        return Err(syn::Error::new_spanned(
                            item,
                            "max_bytes must be a nonnegative u32 literal",
                        ));
                    };
                    max_bytes = Some(u32::try_from(value).map_err(|_| {
                        syn::Error::new_spanned(
                            &item,
                            "max_bytes must be a nonnegative u32 literal",
                        )
                    })?);
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        item,
                        format!("unknown field option `{option}`"),
                    ));
                }
            }
        }
        if max_bytes.is_some() && (min.is_some() || max.is_some()) {
            return Err(syn::Error::new_spanned(
                entry,
                "string and numeric constraints cannot be combined",
            ));
        }
        if let (Some(min), Some(max)) = (&min, &max)
            && compare(&min.value, &max.value)? == std::cmp::Ordering::Greater
        {
            return Err(syn::Error::new_spanned(entry, "minimum exceeds maximum"));
        }
        if let Some(value) = &default {
            if let Some(min) = &min
                && !matches!(value.value, LiteralValue::Number(_))
                && compare(&value.value, &min.value)? == std::cmp::Ordering::Less
            {
                return Err(syn::Error::new(
                    value.expression.span(),
                    "default is below minimum",
                ));
            }
            if let Some(max) = &max
                && !matches!(value.value, LiteralValue::Number(_))
                && compare(&value.value, &max.value)? == std::cmp::Ordering::Greater
            {
                return Err(syn::Error::new(
                    value.expression.span(),
                    "default is above maximum",
                ));
            }
            if let Some(max_bytes) = max_bytes {
                match &value.value {
                    LiteralValue::String(text) if text.len() <= max_bytes as usize => {}
                    LiteralValue::String(_) => {
                        return Err(syn::Error::new(
                            value.expression.span(),
                            "default exceeds max_bytes",
                        ));
                    }
                    _ => {
                        return Err(syn::Error::new(
                            value.expression.span(),
                            "max_bytes requires a string default",
                        ));
                    }
                }
            }
        }
        if default.is_some() && default_value.is_some() {
            return Err(syn::Error::new_spanned(
                &entry,
                "default and default_value are mutually exclusive",
            ));
        }
        fields.push(Field {
            binding,
            id: required(id, "field id")?,
            name,
            default,
            default_value,
            min,
            max,
            max_bytes,
        });
    }
    Ok(fields)
}

fn compare(a: &LiteralValue, b: &LiteralValue) -> Result<std::cmp::Ordering> {
    match (a, b) {
        (LiteralValue::Integer(a), LiteralValue::Integer(b)) => Ok(a.cmp(b)),
        (LiteralValue::Number(a), LiteralValue::Number(b)) => {
            Ok(a.partial_cmp(b).expect("finite numeric literals"))
        }
        _ => Err(syn::Error::new(
            Span::call_site(),
            "default and numeric bounds must use the same scalar literal type",
        )),
    }
}

impl ScalarLiteral {
    fn from_meta(meta: &Meta) -> Result<Self> {
        let Meta::NameValue(value) = meta else {
            return Err(syn::Error::new_spanned(meta, "expected a scalar literal"));
        };
        let (literal, negative) = match &value.value {
            Expr::Lit(value) => (&value.lit, false),
            Expr::Unary(ExprUnary {
                op: UnOp::Neg(_),
                expr,
                ..
            }) => match &**expr {
                Expr::Lit(value) => (&value.lit, true),
                _ => {
                    return Err(syn::Error::new_spanned(
                        expr,
                        "expected a numeric literal after minus",
                    ));
                }
            },
            _ => {
                return Err(syn::Error::new_spanned(
                    &value.value,
                    "default and constraints require scalar literals, not expressions",
                ));
            }
        };
        let scalar =
            match literal {
                Lit::Bool(_) if !negative => LiteralValue::Boolean,
                Lit::Str(text) if !negative => {
                    if text.value().len() > 64 * 1024 {
                        return Err(syn::Error::new(
                            text.span(),
                            "default string exceeds 64 KiB",
                        ));
                    }
                    LiteralValue::String(text.value())
                }
                Lit::Int(number) if number.suffix().is_empty() || number.suffix() == "i64" => {
                    let absolute = number.base10_parse::<i128>()?;
                    let signed = if negative { -absolute } else { absolute };
                    LiteralValue::Integer(i64::try_from(signed).map_err(|_| {
                        syn::Error::new(number.span(), "integer literal exceeds i64")
                    })?)
                }
                Lit::Float(number) if number.suffix().is_empty() || number.suffix() == "f64" => {
                    let absolute = number.base10_parse::<f64>()?;
                    let signed = if negative { -absolute } else { absolute };
                    if !signed.is_finite() {
                        return Err(syn::Error::new(
                            number.span(),
                            "number literal must be finite",
                        ));
                    }
                    LiteralValue::Number(signed)
                }
                _ => {
                    return Err(syn::Error::new(
                        literal.span(),
                        "expected bool, i64, f64 or string literal",
                    ));
                }
            };
        Ok(Self {
            expression: value.value.clone(),
            value: scalar,
        })
    }

    fn numeric(self) -> Result<Self> {
        if matches!(
            self.value,
            LiteralValue::Integer(_) | LiteralValue::Number(_)
        ) {
            Ok(self)
        } else {
            Err(syn::Error::new(
                self.expression.span(),
                "numeric bounds require i64 or f64 literals",
            ))
        }
    }
}

fn parse_errors(meta: &Meta) -> Result<Vec<ErrorSpec>> {
    let mut errors = vec![];
    let mut ids = BTreeSet::new();
    for entry in list(meta)? {
        if entry.path().get_ident().is_none() {
            return Err(syn::Error::new_spanned(
                &entry,
                "expected a business error name",
            ));
        }
        let (mut id, mut name, mut description) = (None, None, None);
        let mut seen = BTreeSet::new();
        for item in list(&entry)? {
            let option = option_name(&item)?;
            unique(&mut seen, &option, item.span())?;
            match option.as_str() {
                "id" => {
                    let value = string(&item)?;
                    key(&value)?;
                    id = Some(value);
                }
                "name" => {
                    let value = string(&item)?;
                    label(&value)?;
                    name = Some(value);
                }
                "description" => description = Some(string(&item)?),
                _ => {
                    return Err(syn::Error::new_spanned(
                        item,
                        format!("unknown error option `{option}`"),
                    ));
                }
            }
        }
        let id = required(id, "error id")?;
        unique(&mut ids, &id.value(), id.span())?;
        errors.push(ErrorSpec {
            id,
            name: required(name, "error name")?,
            description: required(description, "error description")?,
        });
    }
    Ok(errors)
}

impl Parse for LibraryArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let (
            mut id,
            mut namespace,
            mut ver,
            mut name,
            mut description,
            mut category,
            mut functions,
        ) = (None, None, None, None, None, None, None);
        let mut seen = BTreeSet::new();
        let mut guest = false;
        let mut buffer_profile = false;
        let mut typed_profile = false;
        let mut host_task_profile = false;
        let mut public_number_profile = false;
        let mut animator_profile = false;
        let mut types = None;
        while !input.is_empty() {
            let option: Ident = input.parse()?;
            unique(&mut seen, &option.to_string(), option.span())?;
            input.parse::<Token![:]>()?;
            match option.to_string().as_str() {
                "id" => {
                    let value = input.parse()?;
                    dotted(&value)?;
                    id = Some(value);
                }
                "namespace" => {
                    let value: LitStr = input.parse()?;
                    let text = value.value();
                    if text.len() != 36
                        || text.bytes().enumerate().any(|(i, c)| {
                            if [8, 13, 18, 23].contains(&i) {
                                c != b'-'
                            } else {
                                !c.is_ascii_hexdigit() || c.is_ascii_uppercase()
                            }
                        })
                        || text.bytes().filter(|c| *c != b'-').all(|c| c == b'0')
                    {
                        return Err(syn::Error::new(
                            value.span(),
                            "namespace must be a non-nil lowercase UUID",
                        ));
                    }
                    namespace = Some(value);
                }
                "version" => {
                    let value = input.parse()?;
                    version(&value)?;
                    ver = Some(value);
                }
                "name" => {
                    let value = input.parse()?;
                    label(&value)?;
                    name = Some(value);
                }
                "description" => description = Some(input.parse()?),
                "category" => {
                    let value = input.parse()?;
                    label(&value)?;
                    category = Some(value);
                }
                "functions" => {
                    let contents;
                    syn::bracketed!(contents in input);
                    let paths = contents.parse_terminated(Path::parse_mod_style, Token![,])?;
                    let mut unique_paths = BTreeSet::new();
                    for path in &paths {
                        use quote::ToTokens;
                        unique(
                            &mut unique_paths,
                            &path.to_token_stream().to_string(),
                            path.span(),
                        )?;
                    }
                    functions = Some(paths.into_iter().collect());
                }
                "types" => {
                    let contents;
                    syn::bracketed!(contents in input);
                    types = Some(
                        contents
                            .parse_terminated(Path::parse_mod_style, Token![,])?
                            .into_iter()
                            .collect::<Vec<_>>(),
                    );
                }
                "guest" => guest = input.parse::<syn::LitBool>()?.value,
                "profile" => {
                    let profile: LitStr = input.parse()?;
                    animator_profile = profile.value() == "cell.host.animator.task.v1";
                    host_task_profile = profile.value() == "cell.host.task.v1";
                    public_number_profile = profile.value() == "cell.host.public_number.task.v1";
                    match profile.value().as_str() {
                        "cell.host.animator.task.v1" => {
                            buffer_profile = false;
                            typed_profile = false;
                        }
                        "cell.host.public_number.task.v1" => {
                            buffer_profile = false;
                            typed_profile = false;
                        }
                        "cell.host.task.v1" => {
                            buffer_profile = false;
                            typed_profile = false;
                        }
                        "cell.scalar.v1" => {
                            buffer_profile = false;
                            typed_profile = false;
                        }
                        "cell.buffer.v1" => {
                            buffer_profile = true;
                            typed_profile = false;
                        }
                        "cell.typed.v1" => {
                            buffer_profile = false;
                            typed_profile = true;
                        }
                        _ => {
                            return Err(syn::Error::new(
                                profile.span(),
                                "unsupported guest profile",
                            ));
                        }
                    }
                }
                _ => {
                    return Err(syn::Error::new(
                        option.span(),
                        "unknown blueprint library option",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        if (host_task_profile || public_number_profile || animator_profile) && !guest {
            return Err(syn::Error::new(
                Span::call_site(),
                "Host Task profile requires explicit guest:true",
            ));
        }
        if typed_profile && types.is_none() {
            return Err(syn::Error::new(
                Span::call_site(),
                "typed library requires explicit types list, including []",
            ));
        }
        if !typed_profile && types.is_some() {
            return Err(syn::Error::new(
                Span::call_site(),
                "types list requires explicit cell.typed.v1 profile",
            ));
        }
        Ok(Self {
            id: required(id, "id")?,
            namespace: required(namespace, "namespace")?,
            version: required(ver, "version")?,
            name,
            description,
            category,
            functions: required(functions, "functions")?,
            guest,
            buffer_profile,
            typed_profile,
            host_task_profile,
            public_number_profile,
            animator_profile,
            types: types.unwrap_or_default(),
        })
    }
}
