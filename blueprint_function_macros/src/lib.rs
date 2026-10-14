//! Compile-time adapters for explicitly exported scalar Blueprint functions.

use proc_macro::TokenStream;

mod args;
mod data;
mod expand;
mod signature;
mod typed_expand;
#[proc_macro_derive(BlueprintData, attributes(blueprint))]
pub fn blueprint_data(input: TokenStream) -> TokenStream {
    syn::parse::<syn::DeriveInput>(input)
        .and_then(data::derive)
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
