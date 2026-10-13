use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::{Ident, ItemFn, LitStr, Path, Type, spanned::Spanned};

use crate::{
    args::{Call, Effect, Field, FunctionArgs, LibraryArgs, LiteralValue, ScalarLiteral},
    signature,
};

fn sdk_path() -> syn::Result<TokenStream> {
    use proc_macro_crate::{FoundCrate, crate_name};
    match crate_name("cell_blueprint_function") {
        Ok(FoundCrate::Itself) => Ok(quote!(::cell_blueprint_function)),
        Ok(FoundCrate::Name(name)) => {
            let ident = Ident::new(&name, Span::call_site());
            Ok(quote!(::#ident))
        }
        Err(error) => Err(syn::Error::new(
            Span::call_site(),
            format!("cell_blueprint_function SDK dependency is required: {error}"),
        )),
    }
}

pub(crate) fn function(args: FunctionArgs, item: ItemFn) -> syn::Result<TokenStream> {
    let shape = signature::validate(&args, &item)?;
    let sdk = sdk_path()?;
    function_with_sdk(args, item, shape, sdk)
}

pub(crate) fn function_with_sdk(
    args: FunctionArgs,
    item: ItemFn,
    shape: signature::Signature,
    sdk: TokenStream,
) -> syn::Result<TokenStream> {
    let name = &item.sig.ident;
    let helper = generated_ident(name, "__cell_blueprint_");
    let id_const = generated_ident(name, "__cell_blueprint_id_");
    let static_const = generated_ident(name, "__cell_blueprint_static_");
    // Every local name includes an extra prefix before the original identifier,
    // so even a function named __cell_inputs cannot be shadowed by its wrapper.
    let invoke_name = generated_ident(name, "__cell_invoke_");
    let inputs_name = generated_ident(name, "__cell_inputs_");
    let context_name = generated_ident(name, "__cell_context_");
    let library_name = generated_ident(name, "__cell_library_id_");
    let category_name = generated_ident(name, "__cell_default_category_");
    let visibility = &item.vis;
    let cfg = signature::conditional_attributes(&item.attrs)?;
    let id = &args.id;
    let version = &args.version;
    let display_name = args
        .name
        .clone()
        .unwrap_or_else(|| LitStr::new(&name.to_string().trim_start_matches("r#"), name.span()));
    let category = args
        .category
        .as_ref()
        .map(|category| quote!(#category))
        .unwrap_or_else(|| quote!(#category_name));
    let description = LitStr::new(&signature::description(&item), name.span());
    let output_type = &shape.output;
    let output_count = args.outputs.len();
    let mut assertions = vec![];
    let inputs = args
        .inputs
        .iter()
        .map(|field| {
            let ty = shape
                .parameters
                .iter()
                .find(|(name, _)| *name == field.binding)
                .map(|(_, ty)| ty)
                .expect("validated parameter");
            field_spec(field, Some(ty), None, &sdk, false, &mut assertions)
        })
        .collect::<Vec<_>>();
    let parameters = args
        .parameters
        .iter()
        .map(|field| {
            let ty = shape
                .parameters
                .iter()
                .find(|(name, _)| *name == field.binding)
                .map(|(_, ty)| ty)
                .expect("validated parameter");
            field_spec(field, Some(ty), None, &sdk, true, &mut assertions)
        })
        .collect::<Vec<_>>();
    let outputs = args
        .outputs
        .iter()
        .enumerate()
        .map(|(index, field)| {
            field_spec(
                field,
                None,
                Some((output_type, index)),
                &sdk,
                false,
                &mut assertions,
            )
        })
        .collect::<Vec<_>>();
    let static_inputs = args
        .inputs
        .iter()
        .map(|field| {
            let ty = shape
                .parameters
                .iter()
                .find(|(name, _)| *name == field.binding)
                .map(|(_, ty)| ty)
                .expect("validated parameter");
            static_field(field, Some(ty), None, &sdk)
        })
        .collect::<Vec<_>>();
    let static_parameters = args
        .parameters
        .iter()
        .map(|field| {
            let ty = shape
                .parameters
                .iter()
                .find(|(name, _)| *name == field.binding)
                .map(|(_, ty)| ty)
                .expect("validated parameter");
            static_field(field, Some(ty), None, &sdk)
        })
        .collect::<Vec<_>>();
    let static_outputs = args
        .outputs
        .iter()
        .enumerate()
        .map(|(index, field)| static_field(field, None, Some((output_type, index)), &sdk))
        .collect::<Vec<_>>();
    let output_keys = args
        .outputs
        .iter()
        .map(|field| &field.id)
        .collect::<Vec<_>>();
    let values = shape
        .parameters
        .iter()
        .map(|(name, ty)| {
            let field = args
                .inputs
                .iter()
                .chain(&args.parameters)
                .find(|field| *name == field.binding)
                .expect("validated binding");
            let key = &field.id;
            quote_spanned!(ty.span()=> #inputs_name.get::<#ty>(#key)?)
        })
        .collect::<Vec<_>>();
    let effect = match args.effect {
        Effect::Compute => quote!(#sdk::CallableEffect::Compute),
        Effect::Query => quote!(#sdk::CallableEffect::Query),
        Effect::Write => quote!(#sdk::CallableEffect::Write),
    };
    let call = match args.call {
        Call::Function => quote!(#sdk::CallableKind::Function),
        Call::Task => quote!(#sdk::CallableKind::Task),
    };
    let determinism = if args.deterministic {
        quote!(#sdk::CallableDeterminism::InputDeterministic)
    } else {
        quote!(#sdk::CallableDeterminism::Unspecified)
    };
    let epoch = if args.effect == Effect::Query && args.call == Call::Function {
        quote!(#sdk::QueryEpoch::HostEpoch)
    } else {
        quote!(#sdk::QueryEpoch::None)
    };
    let capabilities = &args.capabilities;
    let errors = args.errors.iter().map(|error| {
        let (id, name, description) = (&error.id, &error.name, &error.description);
        quote!(#sdk::CallableErrorSpec {
            code: ::std::format!("{}.{}", #library_name, #id),
            name: ::std::string::String::from(#name),
            description: ::std::string::String::from(#description), retryable: false,
        })
    });
    let static_errors = args.errors.iter().map(|error| {
        let (id, name, description) = (&error.id, &error.name, &error.description);
        quote!(#sdk::guest::StaticError { key: #id, name: #name, description: #description })
    });
    let static_category = args
        .category
        .as_ref()
        .map(|category| quote!(::std::option::Option::Some(#category)))
        .unwrap_or_else(|| quote!(::std::option::Option::None));
    let (context_arg, invoker) = match args.effect {
        Effect::Compute => (quote!(), quote!(#sdk::NativeInvoker::Compute(#invoke_name))),
        Effect::Query => (
            quote!(, #context_name: &#sdk::QueryContext<'_>),
            quote!(#sdk::NativeInvoker::Query(#invoke_name)),
        ),
        Effect::Write => (
            quote!(, #context_name: &mut #sdk::EffectContext<'_>),
            quote!(#sdk::NativeInvoker::Effect(#invoke_name)),
        ),
    };
    let call_args = if shape.context {
        quote!(#context_name, #(#values),*)
    } else {
        quote!(#(#values),*)
    };
    Ok(quote! {
        #item

        #(#cfg)*
        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        #visibility const #id_const: &str = #id;

        #(#cfg)*
        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        #visibility const #static_const: #sdk::guest::StaticCallable = #sdk::guest::StaticCallable {
            id: #id, version: #version, name: #display_name, category: #static_category,
            description: #description, effect: #effect, call_kind: #call,
            determinism: #determinism, query_epoch: #epoch, state_model: #sdk::CallableStateModel::Invocation,
            inputs: &[#(#static_inputs),*], parameters: &[#(#static_parameters),*], outputs: &[#(#static_outputs),*],
            capabilities: &[#(#capabilities),*], errors: &[#(#static_errors),*],
        };

        #(#cfg)*
        const _: () = {
            assert!(<#output_type as #sdk::BlueprintOutputs>::TYPES.len() == #output_count,
                "Blueprint output count does not match the resolved Rust return type");
            #(#assertions)*
        };

        #(#cfg)*
        #[doc(hidden)]
        #visibility fn #helper(#library_name: &str, #category_name: &str) -> #sdk::NativeCallable {
            fn #invoke_name(#inputs_name: &#sdk::PreparedInputs #context_arg) -> #sdk::NodeResult<#sdk::OwnedOutputs> {
                let __cell_result = #name(#call_args);
                #sdk::OwnedOutputs::from_return(__cell_result, &[#(#output_keys),*])
            }
            #sdk::NativeCallable::new(#sdk::CallableSpec {
                id: ::std::string::String::from(#id), version: ::std::string::String::from(#version),
                name: ::std::string::String::from(#display_name), category: ::std::string::String::from(#category),
                description: ::std::string::String::from(#description), effect: #effect, call_kind: #call,
                determinism: #determinism, query_epoch: #epoch, state_model: #sdk::CallableStateModel::Invocation,
                inputs: ::std::vec![#(#inputs),*], parameters: ::std::vec![#(#parameters),*], outputs: ::std::vec![#(#outputs),*],
                capabilities: ::std::vec![#(::std::string::String::from(#capabilities)),*], errors: ::std::vec![#(#errors),*],
            }, #invoker)
        }
    })
}

fn generated_ident(name: &Ident, prefix: &str) -> Ident {
    format_ident!(
        "{}{}",
        prefix,
        name.to_string().trim_start_matches("r#"),
        span = name.span()
    )
}

fn literal_expression(literal: &ScalarLiteral) -> TokenStream {
    let expression = &literal.expression;
    if matches!(literal.value, LiteralValue::String(_)) {
        quote!(::std::string::String::from(#expression))
    } else {
        quote!(#expression)
    }
}

fn static_field(
    field: &Field,
    input_type: Option<&Type>,
    output: Option<(&Type, usize)>,
    sdk: &TokenStream,
) -> TokenStream {
    let key = &field.id;
    let name = field.name.clone().unwrap_or_else(|| {
        LitStr::new(
            field.binding.to_string().trim_start_matches("r#"),
            field.binding.span(),
        )
    });
    let value_type = if let Some(ty) = input_type {
        quote!(<#ty as #sdk::BlueprintScalar>::TYPE)
    } else {
        let (ty, index) = output.expect("output type");
        quote!(<#ty as #sdk::BlueprintOutputs>::TYPES[#index])
    };
    let default = field
        .default
        .as_ref()
        .map(|literal| {
            let value = &literal.expression;
            let variant = match literal.value {
                LiteralValue::Boolean => format_ident!("Boolean"),
                LiteralValue::Integer(_) => format_ident!("Integer"),
                LiteralValue::Number(_) => format_ident!("Number"),
                LiteralValue::String(_) => format_ident!("String"),
            };
            quote!(::std::option::Option::Some(#sdk::guest::StaticScalar::#variant(#value)))
        })
        .unwrap_or_else(|| quote!(::std::option::Option::None));
    let constraints = if let Some(max_bytes) = field.max_bytes {
        quote!(#sdk::guest::StaticConstraints::String { max_bytes: #max_bytes })
    } else if let Some(bound) = field.min.as_ref().or(field.max.as_ref()) {
        let variant = match bound.value {
            LiteralValue::Integer(_) => format_ident!("Integer"),
            LiteralValue::Number(_) => format_ident!("Number"),
            _ => unreachable!("numeric constraint"),
        };
        let option = |value: &Option<ScalarLiteral>| {
            value
                .as_ref()
                .map(|value| {
                    let value = &value.expression;
                    quote!(::std::option::Option::Some(#value))
                })
                .unwrap_or_else(|| quote!(::std::option::Option::None))
        };
        let min = option(&field.min);
        let max = option(&field.max);
        quote!(#sdk::guest::StaticConstraints::#variant { min: #min, max: #max })
    } else {
        quote!(#sdk::guest::StaticConstraints::None)
    };
    quote!(#sdk::guest::StaticField { key: #key, name: #name, value_type: #value_type, default: #default, constraints: #constraints })
}

fn field_spec(
    field: &Field,
    input_type: Option<&Type>,
    output: Option<(&Type, usize)>,
    sdk: &TokenStream,
    parameter: bool,
    assertions: &mut Vec<TokenStream>,
) -> TokenStream {
    let key = &field.id;
    let name = field.name.clone().unwrap_or_else(|| {
        LitStr::new(
            field.binding.to_string().trim_start_matches("r#"),
            field.binding.span(),
        )
    });
    let scalar_type = if let Some(ty) = input_type {
        quote!(<#ty as #sdk::BlueprintScalar>::TYPE)
    } else {
        let (ty, index) = output.expect("field type");
        quote!(<#ty as #sdk::BlueprintOutputs>::TYPES[#index])
    };
    let default = field
        .default
        .as_ref()
        .map(|literal| {
            let ty = input_type.expect("output defaults rejected");
            let expression = literal_expression(literal);
            quote_spanned!(literal.expression.span()=> ::std::option::Option::Some({
                let __cell_default: #ty = #expression;
                <#ty as #sdk::BlueprintScalar>::into_value(__cell_default)
                    .expect("macro-validated scalar literal")
            }))
        })
        .unwrap_or_else(|| quote!(::std::option::Option::None));
    let constraints = if let Some(max_bytes) = field.max_bytes {
        assertions.push(quote_spanned!(field.id.span()=> assert!(matches!(#scalar_type, #sdk::ScalarType::String), "max_bytes requires a string field");));
        quote!(#sdk::ScalarConstraints::String { max_bytes: #max_bytes })
    } else if field.min.is_some() || field.max.is_some() {
        let kind = match &field
            .min
            .as_ref()
            .or(field.max.as_ref())
            .expect("bound")
            .value
        {
            LiteralValue::Integer(_) => format_ident!("Integer"),
            LiteralValue::Number(_) => format_ident!("Number"),
            _ => unreachable!("numeric bound"),
        };
        assertions.push(quote_spanned!(field.id.span()=> assert!(matches!(#scalar_type, #sdk::ScalarType::#kind), "numeric bounds do not match the resolved field type");));
        let bound = |value: &Option<ScalarLiteral>| {
            value
                .as_ref()
                .map(|value| {
                    let expression = &value.expression;
                    quote!(::std::option::Option::Some(#expression))
                })
                .unwrap_or_else(|| quote!(::std::option::Option::None))
        };
        let min = bound(&field.min);
        let max = bound(&field.max);
        quote!(#sdk::ScalarConstraints::#kind { min: #min, max: #max })
    } else {
        quote!(#sdk::ScalarConstraints::None)
    };
    let struct_name = if parameter {
        format_ident!("CallableParameterSpec")
    } else {
        format_ident!("CallablePortSpec")
    };
    quote!(#sdk::#struct_name {
        key: ::std::string::String::from(#key), name: ::std::string::String::from(#name),
        value_type: #scalar_type, default: #default, constraints: #constraints,
    })
}

pub(crate) fn library(args: LibraryArgs) -> syn::Result<TokenStream> {
    library_with_sdk(args, sdk_path()?)
}

pub(crate) fn library_with_sdk(args: LibraryArgs, sdk: TokenStream) -> syn::Result<TokenStream> {
    let LibraryArgs {
        id,
        namespace,
        version,
        name,
        description,
        category,
        functions,
        guest,
    } = args;
    let name = name.unwrap_or_else(|| id.clone());
    let description = description.unwrap_or_else(|| LitStr::new("", Span::call_site()));
    let category = category.unwrap_or_else(|| LitStr::new("函数库", Span::call_site()));
    let helpers = functions
        .iter()
        .map(|path| helper_path(path, "__cell_blueprint_"))
        .collect::<Vec<_>>();
    let ids = functions
        .iter()
        .map(|path| helper_path(path, "__cell_blueprint_id_"))
        .collect::<Vec<_>>();
    let guest_exports = if guest {
        let descriptors = functions
            .iter()
            .map(|path| helper_path(path, "__cell_blueprint_static_"))
            .collect::<Vec<_>>();
        quote! {
            const __CELL_BLUEPRINT_STATIC_LIBRARY: #sdk::guest::StaticLibrary = #sdk::guest::StaticLibrary {
                id: #id, namespace: #namespace, version: #version, name: #name,
                description: #description, category: #category, functions: &[#(#descriptors),*],
            };
            const __CELL_BLUEPRINT_RAW_LEN: usize = #sdk::guest::raw_record_len(&__CELL_BLUEPRINT_STATIC_LIBRARY);
            #[cfg_attr(target_arch = "wasm32", unsafe(link_section = "cell.blueprint.functions.raw.v1"))]
            #[cfg_attr(target_arch = "wasm32", used)]
            static __CELL_BLUEPRINT_RAW: [u8; __CELL_BLUEPRINT_RAW_LEN] =
                #sdk::guest::encode_raw_library::<__CELL_BLUEPRINT_RAW_LEN>(&__CELL_BLUEPRINT_STATIC_LIBRARY);

            /// Native conformance tooling reads exactly the record compiled into the guest.
            #[cfg(not(target_arch = "wasm32"))]
            pub fn blueprint_guest_record() -> &'static [u8] { &__CELL_BLUEPRINT_RAW }

            pub fn blueprint_guest_library() -> #sdk::NodeResult<#sdk::guest::GuestLibrary> {
                #sdk::guest::GuestLibrary::new(
                    #sdk::LibraryIdentity {
                        id: ::std::string::String::from(#id),
                        namespace: #namespace.parse::<#sdk::CellId>().expect("macro-validated non-nil UUID"),
                        version: ::std::string::String::from(#version),
                    },
                    ::std::string::String::from(#name), ::std::string::String::from(#description),
                    ::std::vec![#(#helpers(#id, #category)),*],
                )
            }

            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn cell_abi_version() -> i32 { #sdk::guest::ABI_VERSION as i32 }
            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn cell_alloc(length: i32) -> i32 { #sdk::guest::allocate(length as u32) as i32 }
            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn cell_invoke(entry_key: i32, request_ptr: i32, request_len: i32, response_meta_ptr: i32) -> i32 {
                #sdk::guest::invoke(blueprint_guest_library, entry_key as u32, request_ptr as u32, request_len as u32, response_meta_ptr as u32)
            }
        }
    } else {
        quote!()
    };
    Ok(quote! {
        const _: () = {
            const fn __cell_same_id(a: &str, b: &str) -> bool {
                let (a, b) = (a.as_bytes(), b.as_bytes());
                if a.len() != b.len() { return false; }
                let mut i = 0;
                while i < a.len() { if a[i] != b[i] { return false; } i += 1; }
                true
            }
            let __cell_ids: &[&str] = &[#(#ids),*];
            let mut i = 0;
            while i < __cell_ids.len() {
                let mut j = i + 1;
                while j < __cell_ids.len() {
                    assert!(!__cell_same_id(__cell_ids[i], __cell_ids[j]), "duplicate exported Blueprint function ID");
                    j += 1;
                }
                i += 1;
            }
        };

        pub fn blueprint_library(
            implementation_release: &str,
            targets: ::std::vec::Vec<#sdk::LibraryTarget>,
        ) -> #sdk::NodeResult<#sdk::NativeLibrary> {
            let __cell_identity = #sdk::LibraryIdentity {
                id: ::std::string::String::from(#id),
                namespace: #namespace.parse::<#sdk::CellId>().expect("macro-validated non-nil UUID"),
                version: ::std::string::String::from(#version),
            };
            #sdk::NativeLibrary::new(
                __cell_identity, ::std::string::String::from(#name), ::std::string::String::from(#description),
                ::std::vec![#(#helpers(#id, #category)),*],
                ::std::string::String::from(implementation_release), targets,
            )
        }

        #guest_exports
    })
}

fn helper_path(path: &Path, prefix: &str) -> Path {
    let mut path = path.clone();
    let last = path.segments.last_mut().expect("Rust paths are nonempty");
    last.ident = generated_ident(&last.ident, prefix);
    path
}
