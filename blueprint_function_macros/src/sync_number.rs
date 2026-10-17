use proc_macro2::TokenStream;
use quote::quote;
use syn::{BinOp, Expr, ExprClosure, Pat, UnOp};

pub(crate) fn expand(closure: ExprClosure) -> syn::Result<TokenStream> {
    if closure.asyncness.is_some() || closure.movability.is_some() || closure.inputs.len() != 1 {
        return Err(syn::Error::new_spanned(
            closure,
            "expected |value| closed Number expression",
        ));
    }
    let Some(Pat::Ident(input)) = closure.inputs.first() else {
        return Err(syn::Error::new_spanned(
            closure,
            "expected one plain Number input name",
        ));
    };
    let mut operations = Vec::new();
    lower(&closure.body, &input.ident, &mut operations, 0)?;
    Ok(
        quote! { ::cell_blueprint_function::sync_number::SyncNumberProgram::new(::std::vec![#(#operations),*]) },
    )
}
fn lower(
    expression: &Expr,
    input: &syn::Ident,
    output: &mut Vec<TokenStream>,
    depth: usize,
) -> syn::Result<()> {
    if depth > 32 || output.len() > 1024 {
        return Err(syn::Error::new_spanned(
            expression,
            "Number expression budget exceeded",
        ));
    }
    let prefix = quote! {::cell_blueprint_function::sync_number::SyncNumberOp};
    match expression {
        Expr::Paren(e) => lower(&e.expr, input, output, depth + 1)?,
        Expr::Path(e) if e.path.is_ident(input) => output.push(quote!(#prefix::Input)),
        Expr::Lit(e) => {
            let value = match &e.lit {
                syn::Lit::Float(v) => v.base10_parse::<f64>()?,
                syn::Lit::Int(v) => v.base10_parse::<f64>()?,
                _ => {
                    return Err(syn::Error::new_spanned(
                        e,
                        "only finite Number literals are supported",
                    ));
                }
            };
            if !value.is_finite() {
                return Err(syn::Error::new_spanned(e, "Number literal must be finite"));
            }
            output.push(quote!(#prefix::Constant(#value)));
        }
        Expr::Unary(e) if matches!(e.op, UnOp::Neg(_)) => {
            lower(&e.expr, input, output, depth + 1)?;
            output.push(quote!(#prefix::Negate));
        }
        Expr::Binary(e) => {
            lower(&e.left, input, output, depth + 1)?;
            lower(&e.right, input, output, depth + 1)?;
            output.push(match e.op {
                BinOp::Add(_) => quote!(#prefix::Add),
                BinOp::Sub(_) => quote!(#prefix::Subtract),
                BinOp::Mul(_) => quote!(#prefix::Multiply),
                BinOp::Div(_) => quote!(#prefix::Divide),
                _ => {
                    return Err(syn::Error::new_spanned(
                        e,
                        "only + - * / Number operators are supported",
                    ));
                }
            });
        }
        Expr::MethodCall(e) if e.turbofish.is_none() => {
            lower(&e.receiver, input, output, depth + 1)?;
            let op = match (e.method.to_string().as_str(), e.args.len()) {
                ("abs", 0) => quote!(#prefix::Abs),
                ("min", 1) => {
                    lower(&e.args[0], input, output, depth + 1)?;
                    quote!(#prefix::Min)
                }
                ("max", 1) => {
                    lower(&e.args[0], input, output, depth + 1)?;
                    quote!(#prefix::Max)
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        e,
                        "only abs(), min(Number), max(Number) are supported",
                    ));
                }
            };
            output.push(op);
        }
        _ => {
            return Err(syn::Error::new_spanned(
                expression,
                "expression is outside the closed stateless Number source language",
            ));
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    #[test]
    fn rejects_waits_arbitrary_calls_state_and_nonfinite_literals() {
        for source in [
            "|x| x.await",
            "|x| unknown(x)",
            "|x| { global=x; x }",
            "|x| 1e999",
            "|x,y| x+y",
            "|x| x as i32",
        ] {
            assert!(
                syn::parse_str::<syn::ExprClosure>(source)
                    .and_then(super::expand)
                    .is_err(),
                "{source}"
            );
        }
        assert!(
            syn::parse_str::<syn::ExprClosure>("|x| (x * 2.0 + 1.0).min(10.0)")
                .and_then(super::expand)
                .is_ok()
        );
    }
}
