use std::collections::{BTreeMap, BTreeSet};

use syn::{
    Attribute, FnArg, Ident, ItemFn, Meta, Pat, ReturnType, Token, Type, punctuated::Punctuated,
};

use crate::args::{Call, Effect, FunctionArgs};

pub(crate) struct Signature {
    pub parameters: Vec<(Ident, Type)>,
    pub output: Type,
    pub context: bool,
}

pub(crate) fn validate(args: &FunctionArgs, function: &ItemFn) -> syn::Result<Signature> {
    let signature = &function.sig;
    if signature.asyncness.is_some()
        || signature.unsafety.is_some()
        || signature.abi.is_some()
        || signature.variadic.is_some()
        || !signature.generics.params.is_empty()
        || signature.generics.where_clause.is_some()
    {
        return Err(syn::Error::new_spanned(
            signature,
            "Blueprint functions must be synchronous safe nongeneric Rust free functions",
        ));
    }
    let owned_task = args.observations
        || (args.host_context.as_ref().is_some_and(|s| {
            matches!(s.value().as_str(), "ui_public_property_number" | "animator")
        }) && args.call == Call::Task
            && args.effect == Effect::Write);
    let owned_task_error = if args.observations {
        "observations requires first owned OwnedTaskContext"
    } else {
        "host_context write task requires first owned OwnedTaskContext"
    };
    let mut parameters = vec![];
    let mut context = false;
    for (index, argument) in signature.inputs.iter().enumerate() {
        let FnArg::Typed(argument) = argument else {
            return Err(syn::Error::new_spanned(
                argument,
                "Blueprint functions cannot take self; use a free-function wrapper",
            ));
        };
        let Pat::Ident(pattern) = &*argument.pat else {
            return Err(syn::Error::new_spanned(
                &argument.pat,
                "Blueprint parameters need simple binding names",
            ));
        };
        if pattern.by_ref.is_some() || pattern.subpat.is_some() || !argument.attrs.is_empty() {
            return Err(syn::Error::new_spanned(
                argument,
                "parameter attributes and reference/destructuring patterns are unsupported; use inputs/parameters metadata",
            ));
        }
        if owned_task && index == 0 {
            if matches!(&*argument.ty, Type::Reference(_)) {
                return Err(syn::Error::new_spanned(argument, owned_task_error));
            }
            context = true;
        } else if let Type::Reference(reference) = &*argument.ty {
            let Type::Path(path) = &*reference.elem else {
                return Err(syn::Error::new_spanned(
                    reference,
                    "ordinary references cannot cross a Blueprint call",
                ));
            };
            let context_name = path.path.segments.last().map(|part| part.ident.to_string());
            let expected = if args.buffer {
                "BufferContext"
            } else if args.effect == Effect::Query {
                "QueryContext"
            } else {
                "EffectContext"
            };
            let valid = if args.buffer {
                index == 0
                    && context_name.as_deref() == Some("BufferContext")
                    && reference.mutability.is_some()
            } else {
                index == 0
                    && args.host_reads
                    && args.call == Call::Function
                    && context_name.as_deref() == Some(expected)
                    && reference.mutability.is_some() == (args.effect == Effect::Write)
                    && args.effect != Effect::Compute
            };
            if !valid {
                return Err(syn::Error::new_spanned(
                    reference,
                    if args.buffer {
                        "buffer requires the first &mut BufferContext parameter"
                    } else {
                        "only the first declared host-context parameter may be borrowed: &QueryContext or &mut EffectContext"
                    },
                ));
            }
            context = true;
        } else {
            validate_owned_type(&argument.ty)?;
            parameters.push((pattern.ident.clone(), (*argument.ty).clone()));
        }
    }
    if owned_task && !context {
        return Err(syn::Error::new_spanned(signature, owned_task_error));
    }
    if args.buffer && !context {
        return Err(syn::Error::new_spanned(
            signature,
            "buffer=true requires the first &mut BufferContext parameter",
        ));
    }
    if args.host_reads && !context {
        return Err(syn::Error::new_spanned(
            signature,
            "reads = host requires the first QueryContext/EffectContext parameter",
        ));
    }
    let actual: BTreeMap<_, _> = parameters
        .iter()
        .map(|(name, ty)| (name.to_string(), ty))
        .collect();
    let mut covered = BTreeSet::new();
    for field in args.inputs.iter().chain(&args.parameters) {
        let binding = field.binding.to_string();
        if !actual.contains_key(&binding) {
            return Err(syn::Error::new_spanned(
                &field.binding,
                "metadata names an unknown business parameter",
            ));
        }
        if !covered.insert(binding) {
            return Err(syn::Error::new_spanned(
                &field.binding,
                "business parameter appears in both inputs and parameters",
            ));
        }
    }
    if covered.len() != actual.len() {
        let missing = actual
            .keys()
            .find(|name| !covered.contains(*name))
            .expect("missing parameter");
        return Err(syn::Error::new_spanned(
            signature,
            format!("business parameter `{missing}` is missing from inputs/parameters"),
        ));
    }
    let output = match &signature.output {
        ReturnType::Default => syn::parse_quote!(()),
        ReturnType::Type(_, ty) => {
            validate_owned_type(ty)?;
            (**ty).clone()
        }
    };
    Ok(Signature {
        parameters,
        output,
        context,
    })
}

fn validate_owned_type(ty: &Type) -> syn::Result<()> {
    match ty {
        Type::Reference(_)
        | Type::Ptr(_)
        | Type::BareFn(_)
        | Type::TraitObject(_)
        | Type::ImplTrait(_)
        | Type::Infer(_)
        | Type::Never(_)
        | Type::Slice(_)
        | Type::Macro(_) => Err(syn::Error::new_spanned(
            ty,
            "Blueprint values must be supported owned scalar types",
        )),
        Type::Tuple(tuple) => {
            for element in &tuple.elems {
                validate_owned_type(element)?;
            }
            Ok(())
        }
        Type::Paren(paren) => validate_owned_type(&paren.elem),
        Type::Group(group) => validate_owned_type(&group.elem),
        _ => Ok(()), // Sealed SDK traits check resolved paths, aliases and generic instantiations.
    }
}

/// Only copy attributes that control existence. For example, cfg_attr(...,
/// inline) is valid on the original function but not on its generated consts.
pub(crate) fn conditional_attributes(attributes: &[Attribute]) -> syn::Result<Vec<Attribute>> {
    attributes
        .iter()
        .filter_map(|attribute| match conditional_meta(&attribute.meta) {
            Ok(Some(meta)) => Some(Ok(syn::parse_quote!(#[#meta]))),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        })
        .collect()
}

fn conditional_meta(meta: &Meta) -> syn::Result<Option<Meta>> {
    if meta.path().is_ident("cfg") {
        return Ok(Some(meta.clone()));
    }
    if !meta.path().is_ident("cfg_attr") {
        return Ok(None);
    }
    let Meta::List(list) = meta else {
        return Ok(None);
    };
    let mut parts = list
        .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?
        .into_iter();
    let Some(predicate) = parts.next() else {
        return Err(syn::Error::new_spanned(
            meta,
            "cfg_attr requires a condition",
        ));
    };
    let mut conditions = vec![];
    for part in parts {
        if let Some(meta) = conditional_meta(&part)? {
            conditions.push(meta);
        }
    }
    if conditions.is_empty() {
        Ok(None)
    } else {
        Ok(Some(
            syn::parse_quote!(cfg_attr(#predicate, #(#conditions),*)),
        ))
    }
}

pub(crate) fn description(function: &ItemFn) -> String {
    function
        .attrs
        .iter()
        .filter_map(|attribute| {
            if !attribute.path().is_ident("doc") {
                return None;
            }
            if let Meta::NameValue(value) = &attribute.meta
                && let syn::Expr::Lit(value) = &value.value
                && let syn::Lit::Str(text) = &value.lit
            {
                return Some(text.value().trim().to_owned());
            }
            None
        })
        .collect::<Vec<_>>()
        .join("\n")
}
