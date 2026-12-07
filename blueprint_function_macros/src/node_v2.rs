//! Unified `#[blueprint_node(...)]` attribute macro targeting `cell.node.v2`.
//!
//! Replaces fragmented per-profile macros with one orthogonal declaration syntax
//! and binary-frame dispatch without `.unwrap()` in generated code.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Expr, ExprLit, FnArg, Ident, ItemFn, Lit, Meta, Pat, ReturnType, Token, Type,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

struct NodeV2Args {
    id: syn::LitStr,
    category: Option<syn::LitStr>,
    mode: syn::LitStr,
    capabilities: Vec<syn::LitStr>,
    errors: Vec<syn::LitStr>,
}

impl Parse for NodeV2Args {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut id = None;
        let mut category = None;
        let mut mode = None;
        let mut capabilities = Vec::new();
        let mut errors = Vec::new();

        let metas = Punctuated::<Meta, Token![,]>::parse_terminated(input)?;
        for meta in metas {
            let Meta::NameValue(nv) = meta else {
                return Err(syn::Error::new_spanned(
                    meta,
                    "expected `key = value` attribute argument",
                ));
            };
            let key = nv
                .path
                .get_ident()
                .ok_or_else(|| syn::Error::new_spanned(&nv.path, "expected simple identifier"))?
                .to_string();
            match key.as_str() {
                "id" => id = Some(expect_lit_str(&nv.value)?),
                "category" => category = Some(expect_lit_str(&nv.value)?),
                "mode" => mode = Some(expect_lit_str(&nv.value)?),
                "capabilities" => capabilities = expect_lit_str_array(&nv.value)?,
                "errors" => errors = expect_lit_str_array(&nv.value)?,
                _ => {
                    return Err(syn::Error::new_spanned(
                        &nv.path,
                        "unsupported #[blueprint_node] attribute; allowed: id, category, mode, capabilities, errors",
                    ));
                }
            }
        }

        let id = id.ok_or_else(|| input.error("missing required `id = \"...\"` argument"))?;
        let mode = mode.ok_or_else(|| {
            input.error("missing required `mode = \"sync_pure\" | \"sync_query\" | \"sync_write\" | \"async_task\"`")
        })?;
        Ok(Self {
            id,
            category,
            mode,
            capabilities,
            errors,
        })
    }
}

fn expect_lit_str(expr: &Expr) -> syn::Result<syn::LitStr> {
    if let Expr::Lit(ExprLit {
        lit: Lit::Str(lit), ..
    }) = expr
    {
        Ok(lit.clone())
    } else {
        Err(syn::Error::new_spanned(expr, "expected string literal"))
    }
}

fn expect_lit_str_array(expr: &Expr) -> syn::Result<Vec<syn::LitStr>> {
    let Expr::Array(array) = expr else {
        return Err(syn::Error::new_spanned(
            expr,
            "expected array of string literals, e.g. [\"bytes\"]",
        ));
    };
    let mut out = Vec::with_capacity(array.elems.len());
    for elem in &array.elems {
        out.push(expect_lit_str(elem)?);
    }
    Ok(out)
}

pub(crate) fn expand(
    attributes: proc_macro::TokenStream,
    item: ItemFn,
) -> syn::Result<TokenStream> {
    let args: NodeV2Args = syn::parse(attributes)?;
    let sig = &item.sig;
    if sig.asyncness.is_some()
        || sig.unsafety.is_some()
        || sig.abi.is_some()
        || sig.variadic.is_some()
        || !sig.generics.params.is_empty()
        || sig.generics.where_clause.is_some()
    {
        return Err(syn::Error::new_spanned(
            sig,
            "#[blueprint_node] functions must be synchronous safe non-generic free functions",
        ));
    }

    let mode_tokens = match args.mode.value().as_str() {
        "sync_pure" => quote!(::cell_blueprint_function::node_v2::ExecutionMode::SyncPure),
        "sync_query" => quote!(::cell_blueprint_function::node_v2::ExecutionMode::SyncQuery),
        "sync_write" => quote!(::cell_blueprint_function::node_v2::ExecutionMode::SyncWrite),
        "async_task" => quote!(::cell_blueprint_function::node_v2::ExecutionMode::AsyncTask),
        _ => {
            return Err(syn::Error::new_spanned(
                &args.mode,
                "invalid mode; expected sync_pure, sync_query, sync_write, or async_task",
            ));
        }
    };
    let is_async = args.mode.value() == "async_task";

    let mut cap_tokens = Vec::with_capacity(args.capabilities.len());
    for cap in &args.capabilities {
        let token = match cap.value().as_str() {
            "bytes" => quote!(::cell_blueprint_function::node_v2::Capability::Bytes),
            "progress" => {
                if !is_async {
                    return Err(syn::Error::new_spanned(
                        cap,
                        "`progress` capability requires `mode = \"async_task\"`",
                    ));
                }
                quote!(::cell_blueprint_function::node_v2::Capability::Progress)
            }
            "ui_widget" => quote!(::cell_blueprint_function::node_v2::Capability::BoundObject(
                ::cell_blueprint_function::HostContextObjectKind::UiWidget
            )),
            "animator" => quote!(::cell_blueprint_function::node_v2::Capability::BoundObject(
                ::cell_blueprint_function::HostContextObjectKind::Animator
            )),
            _ => {
                return Err(syn::Error::new_spanned(
                    cap,
                    "unsupported capability; expected bytes, progress, ui_widget, or animator",
                ));
            }
        };
        cap_tokens.push(token);
    }

    let mut params: Vec<(Ident, Type)> = Vec::new();
    for input in &sig.inputs {
        let FnArg::Typed(pat_ty) = input else {
            return Err(syn::Error::new_spanned(
                input,
                "#[blueprint_node] cannot take self; use a free function",
            ));
        };
        let Pat::Ident(pat_ident) = &*pat_ty.pat else {
            return Err(syn::Error::new_spanned(
                &pat_ty.pat,
                "#[blueprint_node] parameters must be simple identifiers",
            ));
        };
        if matches!(&*pat_ty.ty, Type::Reference(_)) {
            return Err(syn::Error::new_spanned(
                &pat_ty.ty,
                "#[blueprint_node] parameters must be owned FrameCodec values",
            ));
        }
        params.push((pat_ident.ident.clone(), (*pat_ty.ty).clone()));
    }

    let return_ty: Type = match &sig.output {
        ReturnType::Default => syn::parse_quote!(()),
        ReturnType::Type(_, ty) => (**ty).clone(),
    };

    let fn_ident = &sig.ident;
    let vis = &item.vis;
    let contract_fn = format_ident!("{}_contract", fn_ident);
    let invoke_fn = format_ident!("{}_invoke_frame", fn_ident);

    let id_lit = &args.id;
    let cat_lit = args
        .category
        .as_ref()
        .map(|c| quote!(#c.to_owned()))
        .unwrap_or_else(|| quote!(String::new()));
    let error_lits = &args.errors;

    let input_descriptors: Vec<_> = params
        .iter()
        .map(|(ident, ty)| {
            let name = ident.to_string();
            quote! {
                ::cell_blueprint_function::node_v2::PortDescriptor {
                    name: #name.to_owned(),
                    kind: <#ty as ::cell_blueprint_function::node_v2::FrameCodec>::PORT_KIND,
                }
            }
        })
        .collect();

    let expected_arity = params.len();
    let decode_args: Vec<_> = params
        .iter()
        .map(|(ident, ty)| {
            quote! {
                let #ident = <#ty as ::cell_blueprint_function::node_v2::FrameCodec>::from_frame_value(
                    __iter.next().ok_or(::cell_blueprint_function::node_v2::FrameError::TypeMismatch(
                        "missing input argument in binary frame"
                    ))?
                )?;
            }
        })
        .collect();
    let call_args: Vec<_> = params.iter().map(|(ident, _)| ident).collect();

    Ok(quote! {
        #item

        #vis fn #contract_fn() -> ::cell_blueprint_function::node_v2::NodeContractV2 {
            ::cell_blueprint_function::node_v2::NodeContractV2 {
                id: #id_lit.to_owned(),
                category: #cat_lit,
                mode: #mode_tokens,
                capabilities: vec![#(#cap_tokens),*],
                inputs: vec![#(#input_descriptors),*],
                outputs: <#return_ty as ::cell_blueprint_function::node_v2::NodeReturnV2>::output_descriptors(),
                error_codes: vec![#(#error_lits.to_owned()),*],
            }
        }

        #vis fn #invoke_fn(
            request_bytes: &[u8],
        ) -> ::std::result::Result<Vec<u8>, ::cell_blueprint_function::node_v2::FrameError> {
            let __limits = ::cell_blueprint_function::node_v2::FrameLimits::default();
            let __inputs = ::cell_blueprint_function::node_v2::decode_request_frame(request_bytes, __limits)?;
            if __inputs.len() != #expected_arity {
                return Err(::cell_blueprint_function::node_v2::FrameError::TypeMismatch(
                    "input arity does not match #[blueprint_node] signature"
                ));
            }
            let mut __iter = __inputs.into_iter();
            #(#decode_args)*
            let __ret = #fn_ident(#(#call_args),*);
            let __outcome = ::cell_blueprint_function::node_v2::NodeReturnV2::into_outcome(__ret);
            ::cell_blueprint_function::node_v2::encode_response_frame(&__outcome, __limits)
        }
    })
}
