use crate::{
    args::{Call, Field, FunctionArgs, LibraryArgs, LiteralValue, ScalarLiteral},
    signature,
};
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{ItemFn, LitStr, Path, Type};
fn helper(path: &Path, prefix: &str) -> Path {
    let mut path = path.clone();
    let last = path.segments.last_mut().expect("path");
    last.ident = format_ident!(
        "{}{}",
        prefix,
        last.ident.to_string().trim_start_matches("r#")
    );
    path
}
fn constraints(field: &Field, sdk: &TokenStream) -> TokenStream {
    if let Some(max_bytes) = field.max_bytes {
        return quote!(#sdk::typed::StaticConstraints::String {max_bytes:#max_bytes});
    }
    let Some(bound) = field.min.as_ref().or(field.max.as_ref()) else {
        return quote!(#sdk::typed::StaticConstraints::None);
    };
    let variant = match bound.value {
        LiteralValue::Integer(_) => quote!(Integer),
        LiteralValue::Number(_) => quote!(Number),
        _ => unreachable!("numeric parser"),
    };
    let option = |value: &Option<ScalarLiteral>| {
        value
            .as_ref()
            .map(|v| {
                let expr = &v.expression;
                quote!(::std::option::Option::Some(#expr))
            })
            .unwrap_or_else(|| quote!(::std::option::Option::None))
    };
    let min = option(&field.min);
    let max = option(&field.max);
    quote!(#sdk::typed::StaticConstraints::#variant {min:#min,max:#max})
}
fn field(
    field: &Field,
    input: Option<&Type>,
    output: Option<(&Type, usize)>,
    parameter: bool,
    sdk: &TokenStream,
) -> TokenStream {
    let key = &field.id;
    let name = field
        .name
        .clone()
        .unwrap_or_else(|| LitStr::new(&field.binding.to_string(), field.binding.span()));
    let (data_type, bounds) = if let Some(ty) = input {
        (
            quote!(<#ty as #sdk::typed::BlueprintData>::DATA_TYPE),
            quote!(<#ty as #sdk::typed::BlueprintData>::INTEGER_BOUNDS),
        )
    } else {
        let (ty, index) = output.expect("output");
        (
            quote!(<#ty as #sdk::typed::BlueprintDataOutputs>::TYPES[#index]),
            quote!(<#ty as #sdk::typed::BlueprintDataOutputs>::INTEGER_BOUNDS[#index]),
        )
    };
    let constraints = constraints(field, sdk);
    let default = if let Some(path) = &field.default_value {
        quote!(::std::option::Option::Some(#path))
    } else {
        field
            .default
            .as_ref()
            .map(|value| {
                let expr = &value.expression;
                let variant = match value.value {
                    LiteralValue::Boolean => quote!(Boolean),
                    LiteralValue::Integer(_) => quote!(Integer),
                    LiteralValue::Number(_) => quote!(Number),
                    LiteralValue::String(_) => quote!(String),
                };
                quote!(::std::option::Option::Some(#sdk::guest::StaticScalar::#variant(#expr)))
            })
            .unwrap_or_else(|| quote!(::std::option::Option::None))
    };
    quote!((#sdk::typed::StaticTypedField {key:#key,name:#name,data_type:#data_type,default:#default,constraints:#constraints,integer_bounds:#bounds}).checked(#parameter))
}
pub(crate) fn function(
    args: FunctionArgs,
    item: ItemFn,
    shape: signature::Signature,
    sdk: TokenStream,
) -> syn::Result<TokenStream> {
    let name = &item.sig.ident;
    let visibility = &item.vis;
    let helper = format_ident!("__cell_blueprint_{}", name);
    let id_const = format_ident!("__cell_blueprint_id_{}", name);
    let descriptor = format_ident!("__cell_blueprint_typed_static_{}", name);
    let invoke = format_ident!("__cell_typed_invoke_{}", name);
    let inputs_name = format_ident!("__cell_typed_inputs_{}", name);
    let cfg = signature::conditional_attributes(&item.attrs)?;
    let output = &shape.output;
    let count = args.outputs.len();
    let keys = args.outputs.iter().map(|f| &f.id).collect::<Vec<_>>();
    let id = &args.id;
    let version = &args.version;
    let label = args
        .name
        .clone()
        .unwrap_or_else(|| LitStr::new(&name.to_string(), name.span()));
    let category = args
        .category
        .as_ref()
        .map(|v| quote!(::std::option::Option::Some(#v)))
        .unwrap_or_else(|| quote!(::std::option::Option::None));
    let description = LitStr::new(&signature::description(&item), Span::call_site());
    let inputs = args
        .inputs
        .iter()
        .map(|f| {
            field(
                f,
                Some(
                    &shape
                        .parameters
                        .iter()
                        .find(|(name, _)| *name == f.binding)
                        .unwrap()
                        .1,
                ),
                None,
                false,
                &sdk,
            )
        })
        .collect::<Vec<_>>();
    let parameters = args
        .parameters
        .iter()
        .map(|f| {
            field(
                f,
                Some(
                    &shape
                        .parameters
                        .iter()
                        .find(|(name, _)| *name == f.binding)
                        .unwrap()
                        .1,
                ),
                None,
                true,
                &sdk,
            )
        })
        .collect::<Vec<_>>();
    let outputs = args
        .outputs
        .iter()
        .enumerate()
        .map(|(i, f)| field(f, None, Some((output, i)), false, &sdk))
        .collect::<Vec<_>>();
    let values = shape
        .parameters
        .iter()
        .map(|(name, ty)| {
            if let Some(field) = args.inputs.iter().find(|f| f.binding == *name) {
                let key = &field.id;
                quote!(#inputs_name.get::<#ty>(#key)?)
            } else {
                let field = args.parameters.iter().find(|f| f.binding == *name).unwrap();
                let key = &field.id;
                quote!(#inputs_name.get_parameter::<#ty>(#key)?)
            }
        })
        .collect::<Vec<_>>();
    let call = if args.call == Call::Function {
        quote!(Function)
    } else {
        quote!(Task)
    };
    let determinism = if args.deterministic {
        quote!(InputDeterministic)
    } else {
        quote!(Unspecified)
    };
    let errors = args.errors.iter().map(|e| {
        let (key, name, description) = (&e.id, &e.name, &e.description);
        quote!(#sdk::guest::StaticError {key:#key,name:#name,description:#description})
    });
    Ok(quote! {
        #item
        #(#cfg)* #[allow(non_upper_case_globals)] #visibility const #id_const:&str=#id;
        #(#cfg)* #[allow(non_upper_case_globals)] #visibility const #descriptor:#sdk::typed::StaticTypedCallable=#sdk::typed::StaticTypedCallable {id:#id,version:#version,name:#label,category:#category,description:#description,call_kind:#sdk::CallableKind::#call,determinism:#sdk::CallableDeterminism::#determinism,inputs:&[#(#inputs),*],parameters:&[#(#parameters),*],outputs:&[#(#outputs),*],errors:&[#(#errors),*]};
        #(#cfg)* const _:()=::core::assert!(<#output as #sdk::typed::BlueprintDataOutputs>::TYPES.len()==#count,"typed output slot count differs from actual Rust return");
        #(#cfg)* fn #invoke(#inputs_name:&#sdk::typed::PreparedInputs<'_>)->#sdk::NodeResult<#sdk::typed::OwnedOutputs> {#sdk::typed::OwnedOutputs::from_return(#name(#(#values),*),&[#(#keys),*],#inputs_name.context())}
        #(#cfg)* #visibility fn #helper(__cell_library_id:&str,__cell_category:&str,__cell_namespace:#sdk::CellId)->#sdk::NodeResult<#sdk::NativeCallable> {::std::result::Result::Ok(#sdk::NativeCallable::new(#descriptor.spec(__cell_namespace,__cell_library_id,__cell_category)?,#sdk::NativeInvoker::TypedCompute(#invoke)))}
    })
}
pub(crate) fn library(args: LibraryArgs, sdk: TokenStream) -> syn::Result<TokenStream> {
    let id = &args.id;
    let namespace = &args.namespace;
    let version = &args.version;
    let name = args.name.as_ref().unwrap_or(id);
    let description = args
        .description
        .clone()
        .unwrap_or_else(|| LitStr::new("", Span::call_site()));
    let category = args
        .category
        .clone()
        .unwrap_or_else(|| LitStr::new("函数库", Span::call_site()));
    let helpers = args
        .functions
        .iter()
        .map(|p| helper(p, "__cell_blueprint_"))
        .collect::<Vec<_>>();
    let descriptors = args
        .functions
        .iter()
        .map(|p| helper(p, "__cell_blueprint_typed_static_"))
        .collect::<Vec<_>>();
    let types = &args.types;
    let guest = if args.guest {
        quote! {
            const __CELL_TYPED_LIBRARY:#sdk::typed::raw::StaticTypedLibrary=#sdk::typed::raw::StaticTypedLibrary {id:#id,namespace:#namespace,version:#version,name:#name,description:#description,category:#category,types:&[#(<#types as #sdk::typed::BlueprintData>::DECLARATION.expect("explicit named types required")),*],functions:&[#(#descriptors),*]};
            const __CELL_TYPED_RAW_LEN:usize=#sdk::typed::raw::raw_record_len(&__CELL_TYPED_LIBRARY);
            #[cfg_attr(target_arch="wasm32",unsafe(link_section="cell.blueprint.functions.raw.typed.v1"))]
            #[cfg_attr(target_arch="wasm32",used)]
            static __CELL_TYPED_RAW:[u8;__CELL_TYPED_RAW_LEN]=#sdk::typed::raw::encode_raw_library::<__CELL_TYPED_RAW_LEN>(&__CELL_TYPED_LIBRARY);
            #[cfg(not(target_arch="wasm32"))]
            pub fn blueprint_guest_record()->&'static [u8] {&__CELL_TYPED_RAW}
            pub fn blueprint_guest_library()->#sdk::NodeResult<#sdk::guest::GuestLibrary> {
                let namespace=#namespace.parse::<#sdk::CellId>().expect("macro UUID");
                #sdk::guest::GuestLibrary::new_typed(#sdk::LibraryIdentity {id:#id.into(),namespace,version:#version.into()},#name.into(),#description.into(),::std::vec![#(<#types as #sdk::typed::BlueprintData>::DECLARATION.expect("named types").resolve(namespace)?),*],::std::vec![#(#helpers(#id,#category,namespace)?),*])
            }
            #[cfg(target_arch="wasm32")]
            #[unsafe(no_mangle)] pub extern "C" fn cell_abi_version()->i32 {1}
            #[cfg(target_arch="wasm32")]
            #[unsafe(no_mangle)] pub extern "C" fn cell_alloc(length:i32)->i32 {#sdk::guest::allocate_typed(length as u32) as i32}
            #[cfg(target_arch="wasm32")]
            #[unsafe(no_mangle)] pub extern "C" fn cell_invoke(entry_key:i32,request_ptr:i32,request_len:i32,response_meta_ptr:i32)->i32 {#sdk::guest::invoke_typed(blueprint_guest_library,entry_key as u32,request_ptr as u32,request_len as u32,response_meta_ptr as u32)}
        }
    } else {
        quote!()
    };
    Ok(quote! {
        const _:()={let _=#sdk::typed::raw::StaticTypedLibrary {id:#id,namespace:#namespace,version:#version,name:#name,description:#description,category:#category,types:&[#(<#types as #sdk::typed::BlueprintData>::DECLARATION.expect("explicit named types required")),*],functions:&[#(#descriptors),*]}.checked();};
        pub fn blueprint_library(implementation_release:&str,targets: ::std::vec::Vec<#sdk::LibraryTarget>)->#sdk::NodeResult<#sdk::NativeLibrary> {
            let namespace=#namespace.parse::<#sdk::CellId>().expect("macro validated UUID");
            let types=::std::vec![#(<#types as #sdk::typed::BlueprintData>::DECLARATION.ok_or_else(||#sdk::NodeError::invalid_contract("types list requires explicit named declarations"))?.resolve(namespace)?),*];
            #sdk::NativeLibrary::new_typed(#sdk::LibraryIdentity {id:#id.into(),namespace,version:#version.into()},#name.into(),#description.into(),types,::std::vec![#(#helpers(#id,#category,namespace)?),*],implementation_release.into(),targets)
        }
        #guest
    })
}
