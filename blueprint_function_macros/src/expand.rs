use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::{Ident, ItemFn, LitStr, Path, Type, spanned::Spanned};

use crate::{
    args::{Call, Effect, Field, FunctionArgs, LibraryArgs, LiteralValue, ScalarLiteral},
    signature,
};

pub(crate) fn sdk_path() -> syn::Result<TokenStream> {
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
    if args.typed {
        return crate::typed_expand::function(args, item, shape, sdk);
    }
    let name = &item.sig.ident;
    let helper = generated_ident(name, "__cell_blueprint_");
    let id_const = generated_ident(name, "__cell_blueprint_id_");
    let static_const = generated_ident(name, "__cell_blueprint_static_");
    let buffer_const = generated_ident(name, "__cell_blueprint_buffer_");
    let observations_const = generated_ident(name, "__cell_blueprint_observations_");
    let observations = args.observations
        || (args.host_context.as_ref().is_some_and(|s| {
            matches!(s.value().as_str(), "ui_public_property_number" | "animator")
        }) && args.call == Call::Task
            && args.effect == Effect::Write);
    let host_context_flag = generated_ident(name, "__cell_blueprint_host_context_");
    let has_host_context = args.host_context.is_some();
    let host_context = if let Some(kind) = &args.host_context {
        if kind.value() == "ui_public_property_number" {
            quote!(::std::option::Option::Some(#sdk::HostContextSpec::UiPublicPropertyNumber))
        } else {
            let kind = match kind.value().as_str() {
                "ui_widget" => quote!(#sdk::HostContextObjectKind::UiWidget),
                "animator" => quote!(#sdk::HostContextObjectKind::Animator),
                _ => return Err(syn::Error::new_spanned(kind, "unknown bound Host context")),
            };
            quote!(::std::option::Option::Some(#sdk::HostContextSpec::BoundObject{object_kind:#kind}))
        }
    } else {
        quote!(::std::option::Option::None)
    };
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
    let resolved_output: Type = if observations {
        let ty = &shape.output;
        syn::parse_quote!(<#ty as #sdk::BlueprintTaskReturn>::Output)
    } else {
        shape.output.clone()
    };
    let output_type = &resolved_output;
    let output_count = args.outputs.len();
    let buffer = args.buffer;
    let outputs_trait = if buffer {
        quote!(#sdk::buffer::BlueprintBufferOutputs)
    } else {
        quote!(#sdk::BlueprintOutputs)
    };
    let prepared_type = if buffer {
        quote!(#sdk::buffer::PreparedInputs)
    } else {
        quote!(#sdk::PreparedInputs)
    };
    let owned_type = if observations {
        quote!(#sdk::NativeTask)
    } else if buffer {
        quote!(#sdk::buffer::OwnedOutputs)
    } else {
        quote!(#sdk::OwnedOutputs)
    };
    let mut assertions = vec![];
    if has_host_context {
        for (_, ty) in &shape.parameters {
            assertions.push(quote!(::std::assert!(
                ::std::matches!(<#ty as #sdk::BlueprintScalar>::TYPE,#sdk::ScalarType::Number),
                "bound object Host context requires Number business fields"
            );));
        }
        assertions.push(quote! {
            let mut __cell_bound_output_i=0;
            while __cell_bound_output_i < <#output_type as #outputs_trait>::TYPES.len() {
                ::std::assert!(::std::matches!(<#output_type as #outputs_trait>::TYPES[__cell_bound_output_i],#sdk::ScalarType::Number),"bound object Host context requires Number business fields");
                __cell_bound_output_i+=1;
            }
        });
    }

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
            field_spec(field, Some(ty), None, &sdk, false, buffer, &mut assertions)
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
            field_spec(field, Some(ty), None, &sdk, true, buffer, &mut assertions)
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
                buffer,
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
            static_field(field, Some(ty), None, &sdk, buffer, false)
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
            static_field(field, Some(ty), None, &sdk, buffer, true)
        })
        .collect::<Vec<_>>();
    let static_outputs = args
        .outputs
        .iter()
        .enumerate()
        .map(|(index, field)| {
            static_field(field, None, Some((output_type, index)), &sdk, buffer, false)
        })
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
    let (context_arg, invoker) = if observations {
        (
            quote!(, #context_name: #sdk::OwnedTaskContext),
            quote!(#sdk::NativeInvoker::TaskFactory(#invoke_name)),
        )
    } else if buffer {
        (
            quote!(, #context_name: &mut #sdk::buffer::BufferContext<'_>),
            quote!(#sdk::NativeInvoker::BufferCompute(#invoke_name)),
        )
    } else {
        match args.effect {
            Effect::Compute => (quote!(), quote!(#sdk::NativeInvoker::Compute(#invoke_name))),
            Effect::Query => (
                quote!(, #context_name: &#sdk::QueryContext<'_>),
                quote!(#sdk::NativeInvoker::Query(#invoke_name)),
            ),
            Effect::Write => (
                quote!(, #context_name: &mut #sdk::EffectContext<'_>),
                quote!(#sdk::NativeInvoker::Effect(#invoke_name)),
            ),
        }
    };
    let call_args = if shape.context {
        quote!(#context_name, #(#values),*)
    } else {
        quote!(#(#values),*)
    };
    let adapt_return = if observations {
        quote!(::std::result::Result::Ok(#sdk::BlueprintTaskReturn::into_native(__cell_result, &[#(#output_keys),*])))
    } else {
        quote!(#owned_type::from_return(__cell_result, &[#(#output_keys),*]))
    };
    Ok(quote! {
        #item

        #(#cfg)*
        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        #visibility const #id_const: &str = #id;
        #(#cfg)*
        #[doc(hidden)]#[allow(non_upper_case_globals)]
        #visibility const #buffer_const:bool=#buffer;
        #(#cfg)*
        #[doc(hidden)]#[allow(non_upper_case_globals)]
        #visibility const #observations_const:bool=#observations;
        #(#cfg)*
        #[doc(hidden)]#[allow(non_upper_case_globals)]
        #visibility const #host_context_flag:bool=#has_host_context;

        #(#cfg)*
        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        #visibility const #static_const: #sdk::guest::StaticCallable = #sdk::guest::StaticCallable {
            host_context:#host_context,
            id: #id, version: #version, name: #display_name, category: #static_category,
            description: #description, effect: #effect, call_kind: #call,
            determinism: #determinism, query_epoch: #epoch, state_model: #sdk::CallableStateModel::Invocation,
            inputs: &[#(#static_inputs),*], parameters: &[#(#static_parameters),*], outputs: &[#(#static_outputs),*],
            capabilities: &[#(#capabilities),*], errors: &[#(#static_errors),*],
        };

        #(#cfg)*
        const _: () = {
            ::std::assert!(<#output_type as #outputs_trait>::TYPES.len() == #output_count,
                "Blueprint output count does not match the resolved Rust return type");
            #(#assertions)*
        };

        #(#cfg)*
        #[doc(hidden)]
        #visibility fn #helper(#library_name: &str, #category_name: &str) -> #sdk::NativeCallable {
            fn #invoke_name(#inputs_name: &#prepared_type #context_arg) -> #sdk::NodeResult<#owned_type> {
                let __cell_result = #name(#call_args);
                #adapt_return
            }
            #sdk::NativeCallable::new(#sdk::CallableSpec {
                host_context:#host_context,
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

fn static_field(
    field: &Field,
    input_type: Option<&Type>,
    output: Option<(&Type, usize)>,
    sdk: &TokenStream,
    buffer: bool,
    parameter: bool,
) -> TokenStream {
    let key = &field.id;
    let name = field.name.clone().unwrap_or_else(|| {
        LitStr::new(
            field.binding.to_string().trim_start_matches("r#"),
            field.binding.span(),
        )
    });
    let field_trait = if buffer {
        quote!(#sdk::buffer::BlueprintBufferField)
    } else {
        quote!(#sdk::BlueprintScalar)
    };
    let outputs_trait = if buffer {
        quote!(#sdk::buffer::BlueprintBufferOutputs)
    } else {
        quote!(#sdk::BlueprintOutputs)
    };
    let value_type = if let Some(ty) = input_type {
        quote!(<#ty as #field_trait>::TYPE)
    } else {
        let (ty, index) = output.expect("output type");
        quote!(<#ty as #outputs_trait>::TYPES[#index])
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
        if buffer {
            quote!(#sdk::guest::StaticConstraints::for_max_bytes(#value_type,#max_bytes))
        } else {
            quote!(#sdk::guest::StaticConstraints::String { max_bytes: #max_bytes })
        }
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
    let range = if let Some(ty) = input_type {
        quote!(<#ty as #field_trait>::INTEGER_BOUNDS)
    } else {
        let (ty, index) = output.expect("output type");
        quote!(<#ty as #outputs_trait>::INTEGER_BOUNDS[#index])
    };
    let checked = if buffer {
        quote!(checked_buffer(#parameter))
    } else {
        quote!(checked())
    };
    quote!((#sdk::guest::StaticField { key: #key, name: #name, value_type: #value_type, default: #default, constraints: (#constraints).with_integer_bounds(#range) }).#checked)
}

fn field_spec(
    field: &Field,
    input_type: Option<&Type>,
    output: Option<(&Type, usize)>,
    sdk: &TokenStream,
    parameter: bool,
    buffer: bool,
    assertions: &mut Vec<TokenStream>,
) -> TokenStream {
    let field = static_field(field, input_type, output, sdk, buffer, parameter);
    assertions.push(quote!(let _ = #field;));
    if parameter {
        quote!((#field).to_parameter())
    } else {
        quote!((#field).to_port())
    }
}

pub(crate) fn library(args: LibraryArgs) -> syn::Result<TokenStream> {
    library_with_sdk(args, sdk_path()?)
}

pub(crate) fn library_with_sdk(args: LibraryArgs, sdk: TokenStream) -> syn::Result<TokenStream> {
    if args.typed_profile {
        return crate::typed_expand::library(args, sdk);
    }
    let LibraryArgs {
        id,
        namespace,
        version,
        name,
        description,
        category,
        functions,
        guest,
        buffer_profile,
        typed_profile: _,
        host_task_profile,
        public_number_profile,
        animator_profile,
        types: _,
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
    let native_constructor = if buffer_profile {
        quote!(new_buffer)
    } else {
        quote!(new)
    };
    let guest_constructor = if animator_profile {
        quote!(new_animator)
    } else if public_number_profile {
        quote!(new_public_number)
    } else if host_task_profile {
        quote!(new_host_task)
    } else if buffer_profile {
        quote!(new_buffer)
    } else {
        quote!(new)
    };
    let raw_len = if animator_profile {
        quote!(animator_raw_record_len)
    } else if public_number_profile {
        quote!(public_number_raw_record_len)
    } else if host_task_profile {
        quote!(host_task_raw_record_len)
    } else if buffer_profile {
        quote!(buffer_raw_record_len)
    } else {
        quote!(raw_record_len)
    };
    let raw_encode = if animator_profile {
        quote!(encode_animator_raw_library)
    } else if public_number_profile {
        quote!(encode_public_number_raw_library)
    } else if host_task_profile {
        quote!(encode_host_task_raw_library)
    } else if buffer_profile {
        quote!(encode_buffer_raw_library)
    } else {
        quote!(encode_raw_library)
    };
    let section_name = if animator_profile {
        "cell.blueprint.functions.raw.host.animator.v1"
    } else if public_number_profile {
        "cell.blueprint.functions.raw.host.public_number.v1"
    } else if host_task_profile {
        "cell.blueprint.functions.raw.host.task.v1"
    } else if buffer_profile {
        "cell.blueprint.functions.raw.buffer.v1"
    } else {
        "cell.blueprint.functions.raw.v1"
    };
    let abi_exports = if animator_profile {
        quote! {
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_abi_version()->i32{1}
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_alloc(n:i32)->i32{#sdk::animator_host::allocate(n as u32) as i32}
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_host_step(e:i32,p:i32,n:i32,r:i32,l:i32,d:i32)->i32{#sdk::animator_host::step(blueprint_guest_library,e as u32,p as u32,n as u32,r as u32,l as u32,d as u32)}
        }
    } else if public_number_profile {
        quote! {
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_abi_version()->i32{1}
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_alloc(n:i32)->i32{#sdk::public_number_host::allocate(n as u32) as i32}
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_host_step(e:i32,p:i32,n:i32,r:i32,l:i32,d:i32)->i32{#sdk::public_number_host::step(blueprint_guest_library,e as u32,p as u32,n as u32,r as u32,l as u32,d as u32)}
        }
    } else if host_task_profile {
        quote! {
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_abi_version()->i32{1}
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_alloc(n:i32)->i32{#sdk::host_task::allocate(n as u32) as i32}
          #[cfg(target_arch="wasm32")] #[unsafe(no_mangle)] pub extern "C" fn cell_host_step(e:i32,p:i32,n:i32,r:i32,l:i32,d:i32)->i32{#sdk::host_task::step(blueprint_guest_library,e as u32,p as u32,n as u32,r as u32,l as u32,d as u32)}
        }
    } else if buffer_profile {
        quote! {
            #[cfg(target_arch="wasm32")]
            #[unsafe(no_mangle)]pub extern "C" fn cell_buffer_abi_version()->i32{1}
            #[cfg(target_arch="wasm32")]
            #[unsafe(no_mangle)]pub extern "C" fn cell_buffer_invoke(entry_key:i32)->i32{#sdk::buffer::invoke(blueprint_guest_library,entry_key as u32)}
        }
    } else {
        quote! {
            #[cfg(target_arch="wasm32")]
            #[unsafe(no_mangle)]pub extern "C" fn cell_abi_version()->i32{#sdk::guest::ABI_VERSION as i32}
            #[cfg(target_arch="wasm32")]
            #[unsafe(no_mangle)]pub extern "C" fn cell_alloc(length:i32)->i32{#sdk::guest::allocate(length as u32)as i32}
            #[cfg(target_arch="wasm32")]
            #[unsafe(no_mangle)]pub extern "C" fn cell_invoke(entry_key:i32,request_ptr:i32,request_len:i32,response_meta_ptr:i32)->i32{#sdk::guest::invoke(blueprint_guest_library,entry_key as u32,request_ptr as u32,request_len as u32,response_meta_ptr as u32)}
        }
    };
    let buffer_flags = functions
        .iter()
        .map(|path| helper_path(path, "__cell_blueprint_buffer_"))
        .collect::<Vec<_>>();
    let observation_flags = functions
        .iter()
        .map(|path| helper_path(path, "__cell_blueprint_observations_"))
        .collect::<Vec<_>>();
    let host_context_flags = functions
        .iter()
        .map(|path| helper_path(path, "__cell_blueprint_host_context_"))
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
            const __CELL_BLUEPRINT_RAW_LEN: usize = #sdk::guest::#raw_len(&__CELL_BLUEPRINT_STATIC_LIBRARY);
            #[cfg_attr(target_arch = "wasm32", unsafe(link_section = #section_name))]
            #[cfg_attr(target_arch = "wasm32", used)]
            static __CELL_BLUEPRINT_RAW: [u8; __CELL_BLUEPRINT_RAW_LEN] =
                #sdk::guest::#raw_encode::<__CELL_BLUEPRINT_RAW_LEN>(&__CELL_BLUEPRINT_STATIC_LIBRARY);

            /// Native conformance tooling reads exactly the record compiled into the guest.
            #[cfg(not(target_arch = "wasm32"))]
            pub fn blueprint_guest_record() -> &'static [u8] { &__CELL_BLUEPRINT_RAW }

            pub fn blueprint_guest_library() -> #sdk::NodeResult<#sdk::guest::GuestLibrary> {
                #sdk::guest::GuestLibrary::#guest_constructor(
                    #sdk::LibraryIdentity {
                        id: ::std::string::String::from(#id),
                        namespace: #namespace.parse::<#sdk::CellId>().expect("macro-validated non-nil UUID"),
                        version: ::std::string::String::from(#version),
                    },
                    ::std::string::String::from(#name), ::std::string::String::from(#description),
                    ::std::vec![#(#helpers(#id, #category)),*],
                )
            }

            #abi_exports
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
            let __cell_host_contexts:&[bool]=&[#(#host_context_flags),*];let mut __cell_host_i=0;
            while __cell_host_i<__cell_host_contexts.len() {
                ::std::assert!(!#guest || #public_number_profile || #animator_profile || !__cell_host_contexts[__cell_host_i],"guest exports cannot borrow a bound Host context");
                __cell_host_i+=1;
            }
            let __cell_observations:&[bool]=&[#(#observation_flags),*];
            let mut __cell_observation_i=0;
            while __cell_observation_i<__cell_observations.len() {
                ::std::assert!((!#guest ||  #host_task_profile || #public_number_profile || #animator_profile || !__cell_observations[__cell_observation_i]) && (!( #host_task_profile || #public_number_profile || #animator_profile) || __cell_observations[__cell_observation_i]),"owned observation Tasks cannot be guest exports");
                __cell_observation_i+=1;
            }
            let __cell_flags:&[bool]=&[#(#buffer_flags),*];let mut __cell_flag_i=0;while __cell_flag_i<__cell_flags.len(){::std::assert!(__cell_flags[__cell_flag_i]==#buffer_profile,"function context and library profile must match");__cell_flag_i+=1;}
            let __cell_ids: &[&str] = &[#(#ids),*];
            let mut i = 0;
            while i < __cell_ids.len() {
                let mut j = i + 1;
                while j < __cell_ids.len() {
                    ::std::assert!(!__cell_same_id(__cell_ids[i], __cell_ids[j]), "duplicate exported Blueprint function ID");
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
            #sdk::NativeLibrary::#native_constructor(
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
