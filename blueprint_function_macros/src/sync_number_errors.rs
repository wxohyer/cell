use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    ExprClosure, Ident, LitStr, Token,
    parse::{Parse, ParseStream},
};

pub(crate) struct Arguments {
    closure: ExprClosure,
    code: LitStr,
}
impl Parse for Arguments {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let closure = input.parse()?;
        input.parse::<Token![,]>()?;
        let key: Ident = input.parse()?;
        if key != "reject_negative" {
            return Err(syn::Error::new_spanned(key, "expected reject_negative"));
        }
        input.parse::<Token![=]>()?;
        let code = input.parse()?;
        if !input.is_empty() {
            return Err(input.error("unexpected Number failure-source argument"));
        }
        Ok(Self { closure, code })
    }
}

pub(crate) fn expand(arguments: Arguments) -> syn::Result<TokenStream> {
    let program = super::sync_number::expand(arguments.closure)?;
    let code = arguments.code;
    let value = code.value();
    if value.len() > 193
        || !value.contains('.')
        || value.split('.').any(|part| {
            part.is_empty()
                || part.len() > 64
                || !part.as_bytes()[0].is_ascii_lowercase()
                || !part.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte)
                })
        })
    {
        return Err(syn::Error::new_spanned(
            code,
            "expected a bounded namespaced ASCII business error code",
        ));
    }
    Ok(quote! {
        (#program).and_then(|program|
            ::cell_blueprint_function::sync_number_errors::SyncNumberFallibleProgram::new(program, #code))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn closed_source_and_exact_literal_option_are_required() {
        let parse =
            |source: &str| syn::parse_str::<super::Arguments>(source).and_then(super::expand);
        assert!(parse("|x| x * 2.0 + 1.0, reject_negative=\"org.cell.qa.negative\"").is_ok());
        for source in [
            "|x| x.await, reject_negative=\"org.cell.qa.negative\"",
            "|x| unknown(x), reject_negative=\"org.cell.qa.negative\"",
            "|x| x, reject_negative=CODE",
            "|x| x, reject_negative=\"not_namespaced\"",
            "|x| x, reject_negative=\"org.cell.qa.Negative\"",
            "|x| x, other=\"org.cell.qa.negative\"",
            "|x| x, reject_negative=\"org.cell.qa.negative\", other=1",
        ] {
            assert!(parse(source).is_err(), "{source}");
        }
    }
}
