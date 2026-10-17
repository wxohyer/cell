use crate::args::{Field, LiteralValue, ScalarLiteral};
use proc_macro2::TokenStream;
use quote::quote;
use std::collections::BTreeSet;
use syn::{
    Attribute, Data, DeriveInput, Fields, Ident, LitStr, Meta, Token, punctuated::Punctuated,
};
fn attribute(attrs: &[Attribute]) -> syn::Result<Vec<Meta>> {
    let mut found = attrs.iter().filter(|a| a.path().is_ident("blueprint"));
    let attr = found.next().ok_or_else(|| {
        syn::Error::new(
            proc_macro2::Span::call_site(),
            "explicit #[blueprint(...)] metadata required",
        )
    })?;
    if let Some(duplicate) = found.next() {
        return Err(syn::Error::new_spanned(
            duplicate,
            "duplicate blueprint metadata",
        ));
    }
    Ok(attr
        .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?
        .into_iter()
        .collect())
}
fn string(meta: &Meta) -> syn::Result<LitStr> {
    let Meta::NameValue(value) = meta else {
        return Err(syn::Error::new_spanned(meta, "string literal required"));
    };
    let syn::Expr::Lit(syn::ExprLit {
        lit: syn::Lit::Str(value),
        ..
    }) = &value.value
    else {
        return Err(syn::Error::new_spanned(meta, "string literal required"));
    };
    Ok(value.clone())
}
struct Root {
    mode: String,
    key: LitStr,
    name: LitStr,
    max_items: Option<u32>,
    bounds: Vec<Meta>,
}
fn root(item: &DeriveInput) -> syn::Result<Root> {
    let mut seen = BTreeSet::new();
    let (mut mode, mut key, mut name, mut max_items) = (None, None, None, None);
    let mut bounds = vec![];
    for meta in attribute(&item.attrs)? {
        let option = meta
            .path()
            .get_ident()
            .ok_or_else(|| syn::Error::new_spanned(&meta, "simple metadata key required"))?
            .to_string();
        if !seen.insert(option.clone()) {
            return Err(syn::Error::new_spanned(meta, "duplicate metadata key"));
        }
        match option.as_str() {
            "record" | "list" | "tag_enum" => {
                if !matches!(meta, Meta::Path(_)) || mode.replace(option).is_some() {
                    return Err(syn::Error::new_spanned(
                        meta,
                        "exactly one record/list/tag_enum kind required",
                    ));
                }
            }
            "key" => {
                let value = string(&meta)?;
                crate::args::key(&value)?;
                key = Some(value);
            }
            "name" => {
                let value = string(&meta)?;
                crate::args::label(&value)?;
                name = Some(value);
            }
            "max_items" => {
                let Meta::NameValue(value) = &meta else {
                    return Err(syn::Error::new_spanned(meta, "literal max_items required"));
                };
                let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Int(value),
                    ..
                }) = &value.value
                else {
                    return Err(syn::Error::new_spanned(meta, "literal max_items required"));
                };
                let count = value.base10_parse::<u32>()?;
                if !(1..=4096).contains(&count) {
                    return Err(syn::Error::new_spanned(meta, "max_items must be 1..4096"));
                }
                max_items = Some(count);
            }
            "min" | "max" => bounds.push(meta),
            _ => return Err(syn::Error::new_spanned(meta, "unknown data metadata key")),
        }
    }
    let mode = mode.ok_or_else(|| {
        syn::Error::new_spanned(item, "explicit record/list/tag_enum kind required")
    })?;
    if mode != "list" && (max_items.is_some() || !bounds.is_empty()) {
        return Err(syn::Error::new_spanned(
            item,
            "capacity/element numeric bounds belong only to List",
        ));
    }
    Ok(Root {
        mode,
        key: key
            .ok_or_else(|| syn::Error::new_spanned(item, "explicit stable type key required"))?,
        name: name.unwrap_or_else(|| LitStr::new(&item.ident.to_string(), item.ident.span())),
        max_items,
        bounds,
    })
}
fn member(attrs: &[Attribute], binding: &Ident) -> syn::Result<Field> {
    let mut entries = vec![];
    for meta in attribute(attrs)? {
        if meta.path().is_ident("key") {
            let Meta::NameValue(value) = meta else {
                return Err(syn::Error::new_spanned(meta, "stable member key required"));
            };
            let expr = value.value;
            entries.push(syn::parse_quote!(id=#expr));
        } else if ["name", "min", "max"]
            .iter()
            .any(|k| meta.path().is_ident(k))
        {
            entries.push(meta);
        } else {
            return Err(syn::Error::new_spanned(
                meta,
                "members support key/name and numeric min/max only",
            ));
        }
    }
    let metadata: Meta = syn::parse2(quote!(members(#binding(#(#entries),*))))?;
    crate::args::fields(&metadata, true)?
        .pop()
        .ok_or_else(|| syn::Error::new_spanned(binding, "member metadata required"))
}
fn constraints(field: &Field, sdk: &TokenStream) -> TokenStream {
    let Some(bound) = field.min.as_ref().or(field.max.as_ref()) else {
        return quote!(#sdk::typed::StaticConstraints::None);
    };
    let variant = match bound.value {
        LiteralValue::Integer(_) => quote!(Integer),
        LiteralValue::Number(_) => quote!(Number),
        _ => unreachable!("parser numeric policy"),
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
pub(crate) fn derive(item: DeriveInput) -> syn::Result<TokenStream> {
    if !item.generics.params.is_empty() || item.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &item.generics,
            "published data types must be explicit non-generic types",
        ));
    }
    let sdk = crate::expand::sdk_path()?;
    let options = root(&item)?;
    let name = &item.ident;
    let key = &options.key;
    let label = &options.name;
    let mut keys = BTreeSet::new();
    let (body, decode, encode) = match (&item.data, options.mode.as_str()) {
        (Data::Struct(data), "record") => {
            let Fields::Named(fields) = &data.fields else {
                return Err(syn::Error::new_spanned(
                    &data.fields,
                    "Record requires fixed named fields",
                ));
            };
            if fields.named.len() > 256 {
                return Err(syn::Error::new_spanned(
                    fields,
                    "record member budget exceeded",
                ));
            }
            let (mut metadata, mut decoders, mut encoders) = (vec![], vec![], vec![]);
            for field in &fields.named {
                let binding = field.ident.as_ref().expect("named field");
                let meta = member(&field.attrs, binding)?;
                if !keys.insert(meta.id.value()) {
                    return Err(syn::Error::new_spanned(
                        &meta.id,
                        "duplicate stable field key",
                    ));
                }
                let member_key = &meta.id;
                let member_name = meta
                    .name
                    .clone()
                    .unwrap_or_else(|| LitStr::new(&binding.to_string(), binding.span()));
                let ty = &field.ty;
                let constraints = constraints(&meta, &sdk);
                metadata.push(quote!((#sdk::typed::StaticMember {key:#member_key,name:#member_name,data_type:<#ty as #sdk::typed::BlueprintData>::DATA_TYPE,constraints:#constraints,integer_bounds:<#ty as #sdk::typed::BlueprintData>::INTEGER_BOUNDS}).checked()));
                decoders.push(quote!(#binding:<#ty as #sdk::typed::BlueprintData>::from_data(context.record_field(value,#key,#member_key)?,context)?));
                encoders.push(quote!((#member_key,<#ty as #sdk::typed::BlueprintData>::into_data(self.#binding,context)?)));
            }
            (
                quote!(#sdk::typed::StaticTypeBody::Record(&[#(#metadata),*])),
                quote!(::std::result::Result::Ok(Self {#(#decoders),*})),
                quote!({context.reserve_rows::<(&str,#sdk::typed::DataValue)>(<Self as #sdk::typed::BlueprintData>::DECLARATION.expect("derived declaration").record_len())?;context.record(#key,::std::vec![#(#encoders),*])}),
            )
        }
        (Data::Struct(data), "list") => {
            let Fields::Unnamed(fields) = &data.fields else {
                return Err(syn::Error::new_spanned(
                    &data.fields,
                    "List requires one Vec<T> newtype field",
                ));
            };
            if fields.unnamed.len() != 1 {
                return Err(syn::Error::new_spanned(
                    fields,
                    "List requires exactly one Vec<T> field",
                ));
            }
            let syn::Type::Path(path) = &fields.unnamed[0].ty else {
                return Err(syn::Error::new_spanned(fields, "List requires Vec<T>"));
            };
            let segment = path
                .path
                .segments
                .last()
                .ok_or_else(|| syn::Error::new_spanned(path, "List requires Vec<T>"))?;
            if segment.ident != "Vec" {
                return Err(syn::Error::new_spanned(
                    path,
                    "List uses an explicit Vec<T> newtype",
                ));
            }
            let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
                return Err(syn::Error::new_spanned(path, "List requires Vec<T>"));
            };
            if arguments.args.len() != 1 {
                return Err(syn::Error::new_spanned(
                    arguments,
                    "List requires one element type",
                ));
            }
            let syn::GenericArgument::Type(element) = &arguments.args[0] else {
                return Err(syn::Error::new_spanned(
                    arguments,
                    "List requires one element type",
                ));
            };
            let max = options.max_items.ok_or_else(|| {
                syn::Error::new_spanned(item.clone(), "explicit finite List max_items required")
            })?;
            let bounds = &options.bounds;
            let meta: Meta = syn::parse2(quote!(members(item(id="element",#(#bounds),*))))?;
            let field = crate::args::fields(&meta, true)?
                .pop()
                .expect("one synthetic element");
            let limits = constraints(&field, &sdk);
            let body = quote!(#sdk::typed::StaticTypeBody::List {element:<#element as #sdk::typed::BlueprintData>::DATA_TYPE,max_items:#max,constraints:(#sdk::typed::StaticMember {key:"element",name:"element",data_type:<#element as #sdk::typed::BlueprintData>::DATA_TYPE,constraints:#limits,integer_bounds:<#element as #sdk::typed::BlueprintData>::INTEGER_BOUNDS}).checked().constraints,integer_bounds:<#element as #sdk::typed::BlueprintData>::INTEGER_BOUNDS});
            (
                body,
                quote!({let values=context.list(value,#key,#max)?;context.reserve_rows::<#element>(values.len())?;let mut output=::std::vec::Vec::<#element>::new();output.try_reserve_exact(values.len()).map_err(|_|#sdk::NodeError::invalid_input("List allocation failed"))?;for value in values {output.push(<#element as #sdk::typed::BlueprintData>::from_data(value,context)?);}::std::result::Result::Ok(Self(output))}),
                quote!({if self.0.len()>#max as usize {return ::std::result::Result::Err(#sdk::NodeError::invalid_output("List exceeds declared capacity"));}context.reserve_rows::<#sdk::typed::DataValue>(self.0.len())?;let mut output=::std::vec::Vec::<#sdk::typed::DataValue>::new();output.try_reserve_exact(self.0.len()).map_err(|_|#sdk::NodeError::invalid_output("List allocation failed"))?;for value in self.0 {output.push(<#element as #sdk::typed::BlueprintData>::into_data(value,context)?);}context.list_value(#key,output)}),
            )
        }
        (Data::Enum(data), "tag_enum") => {
            if data.variants.is_empty() || data.variants.len() > 256 {
                return Err(syn::Error::new_spanned(
                    data.enum_token,
                    "Enum requires 1..256 tags",
                ));
            }
            let (mut metadata, mut decoders, mut encoders) = (vec![], vec![], vec![]);
            for variant in &data.variants {
                if !matches!(variant.fields, Fields::Unit) || variant.discriminant.is_some() {
                    return Err(syn::Error::new_spanned(
                        variant,
                        "tag Enum cannot publish payloads/discriminants",
                    ));
                }
                let meta = member(&variant.attrs, &variant.ident)?;
                if meta.min.is_some() || meta.max.is_some() {
                    return Err(syn::Error::new_spanned(
                        variant,
                        "tag metadata cannot have numeric bounds",
                    ));
                }
                if !keys.insert(meta.id.value()) {
                    return Err(syn::Error::new_spanned(
                        &meta.id,
                        "duplicate stable variant key",
                    ));
                }
                let variant_key = &meta.id;
                let label = meta.name.clone().unwrap_or_else(|| {
                    LitStr::new(&variant.ident.to_string(), variant.ident.span())
                });
                let ident = &variant.ident;
                metadata.push(quote!(#sdk::typed::StaticVariant {key:#variant_key,name:#label}));
                decoders.push(quote!(if variant==context.variant_id(#key,#variant_key)? {return ::std::result::Result::Ok(Self::#ident);}));
                encoders.push(quote!(Self::#ident=>context.tag_value(#key,#variant_key)));
            }
            (
                quote!(#sdk::typed::StaticTypeBody::TagEnum(&[#(#metadata),*])),
                quote!({let variant=context.tag(value,#key)?;#(#decoders)*::std::result::Result::Err(#sdk::NodeError::invalid_input("unknown Enum tag"))}),
                quote!(match self {#(#encoders),*}),
            )
        }
        _ => {
            return Err(syn::Error::new_spanned(
                &item,
                "declared data kind differs from the Rust shape",
            ));
        }
    };
    Ok(quote!(impl #sdk::typed::BlueprintData for #name {
        const DATA_TYPE:#sdk::typed::StaticDataType=#sdk::typed::StaticDataType::Named(#key);
        const DECLARATION: ::std::option::Option<#sdk::typed::StaticTypeDeclaration>=::std::option::Option::Some(#sdk::typed::StaticTypeDeclaration {key:#key,name:#label,body:#body});
        fn from_data(value:&#sdk::typed::DataValue,context:&#sdk::typed::DataContext<'_>)->#sdk::NodeResult<Self> {context.check_type::<Self>()?;#decode}
        fn into_data(self,context:&#sdk::typed::DataContext<'_>)->#sdk::NodeResult<#sdk::typed::DataValue> {context.check_type::<Self>()?;#encode}
    }))
}
