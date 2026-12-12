//! Compile-time adapters for explicitly exported scalar Blueprint functions.

use proc_macro::TokenStream;

mod args;
mod data;
mod expand;
mod node_v2;
mod signature;
mod sync_number;
mod sync_number_errors;
mod typed_expand;
#[proc_macro_derive(BlueprintData, attributes(blueprint))]
pub fn blueprint_data(input: TokenStream) -> TokenStream {
    syn::parse::<syn::DeriveInput>(input)
        .and_then(data::derive)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Publish one ordinary Rust function as a unified `cell.node.v2` Blueprint node
/// using compact binary value frames and orthogonal execution/capability metadata.
#[proc_macro_attribute]
pub fn blueprint_node(attributes: TokenStream, item: TokenStream) -> TokenStream {
    syn::parse::<syn::ItemFn>(item)
        .and_then(|function| node_v2::expand(attributes, function))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Publish one ordinary Rust function through a typed Blueprint adapter.
#[proc_macro_attribute]
pub fn blueprint_function(attributes: TokenStream, item: TokenStream) -> TokenStream {
    let result = (|| {
        let args = syn::parse::<args::FunctionArgs>(attributes)?;
        let function = syn::parse::<syn::ItemFn>(item)?;
        expand::function(args, function)
    })();
    result.unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Declare the exact set of functions exported by one Rust module.
#[proc_macro]
pub fn blueprint_library(input: TokenStream) -> TokenStream {
    syn::parse::<args::LibraryArgs>(input)
        .and_then(expand::library)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[cfg(test)]
mod tests;

/// Compile a closed Number expression to portable source IR. This macro does not
/// compile arbitrary Rust, grant execution permission, or create a certificate.
#[proc_macro]
pub fn blueprint_sync_number(input: TokenStream) -> TokenStream {
    syn::parse::<syn::ExprClosure>(input)
        .and_then(sync_number::expand)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Compile a closed Number expression with a declared negative-input business failure.
#[proc_macro]
pub fn blueprint_sync_number_try(input: TokenStream) -> TokenStream {
    syn::parse::<sync_number_errors::Arguments>(input)
        .and_then(sync_number_errors::expand)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

mod object;
#[proc_macro_derive(BlueprintSnapshot, attributes(snapshot))]
pub fn blueprint_snapshot(item: TokenStream) -> TokenStream {
    syn::parse(item)
        .and_then(object::snapshot)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[proc_macro_attribute]
pub fn blueprint_object(attr: TokenStream, item: TokenStream) -> TokenStream {
    syn::parse(item)
        .and_then(|item| object::expand(attr, item))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
