use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Data, DeriveInput, Fields, FnArg, ImplItem, ItemImpl, LitStr, Pat, ReturnType, parse::Parser,
};

pub fn snapshot(item: DeriveInput) -> syn::Result<TokenStream> {
    let name = &item.ident;
    let Data::Struct(data) = &item.data else {
        return Err(syn::Error::new_spanned(name, "snapshot requires a struct"));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new_spanned(name, "named fields required"));
    };
    let mut ids = vec![];
    let mut descriptors = vec![];
    for field in &fields.named {
        let id = field.ident.as_ref().unwrap();
        let ty = &field.ty;
        let mut key = LitStr::new(&id.to_string(), id.span());
        let mut constraints = None;
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("snapshot")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("key") {
                    key = meta.value()?.parse()?;
                } else if meta.path.is_ident("constraints") {
                    constraints = Some(meta.value()?.parse::<syn::Expr>()?);
                } else {
                    return Err(meta.error("expected key or constraints"));
                }
                Ok(())
            })?;
        }
        let set = constraints.map(|expr| quote! {field.constraints=#expr;});
        ids.push(id);
        descriptors.push(quote! {{
            #[allow(unused_mut)]
            let mut field=scalar_field(#key,<#ty as FrameCodec>::PORT_KIND)?;
            #set
            field
        }});
    }
    Ok(quote! {
        const _:()={
            use ::cell_blueprint_function::{node_v2::*,object::*};
            impl BlueprintSnapshot for #name {
                fn fields()->Result<Vec<Field>,FrameError>{Ok(vec![#(#descriptors),*])}
                fn construct(values:Vec<FrameValue>)->Result<Self,FrameError>{
                    check_values(&Self::fields()?,&values)?;
                    let mut values=values.into_iter();
                    Ok(Self {#(#ids:FrameCodec::from_frame_value(values.next().ok_or(FrameError::UnexpectedEof)?)?),*})
                }
            }
            impl FrameCodec for #name {
                const PORT_KIND:PortValueKind=PortValueKind::Compound;
                fn into_frame_value(self)->FrameValue{
                    let fields=Self::fields().expect("invalid snapshot declaration");
                    FrameValue::Struct(fields.into_iter().map(|f|f.key).zip([#(self.#ids.into_frame_value()),*]).collect())
                }
                fn from_frame_value(value:FrameValue)->Result<Self,FrameError>{
                    let FrameValue::Struct(fields)=value else {return Err(FrameError::TypeMismatch("expected snapshot"))};
                    if !fields.iter().map(|(k,_)|k).eq(Self::fields()?.iter().map(|f|&f.key)){
                        return Err(FrameError::TypeMismatch("snapshot field order"))
                    }
                    Self::construct(fields.into_iter().map(|(_,v)|v).collect())
                }
            }
        };
    })
}

pub fn expand(attr: proc_macro::TokenStream, mut item: ItemImpl) -> syn::Result<TokenStream> {
    if item.trait_.is_some()
        || !item.generics.params.is_empty()
        || item.generics.where_clause.is_some()
    {
        return Err(syn::Error::new_spanned(
            item,
            "expected non-generic inherent impl",
        ));
    }
    let ty = &item.self_ty;
    let mut args = std::collections::BTreeMap::new();
    syn::meta::parser(|meta| {
        let Some(key) = meta.path.get_ident().map(ToString::to_string) else {
            return Err(meta.error("expected key"));
        };
        if !matches!(
            key.as_str(),
            "library" | "namespace" | "version" | "key" | "constructor"
        ) || args.insert(key, meta.value()?.parse::<LitStr>()?).is_some()
        {
            return Err(meta.error("unknown or duplicate object argument"));
        }
        Ok(())
    })
    .parse(attr)?;
    let get = |k: &str| {
        args.get(k)
            .ok_or_else(|| syn::Error::new_spanned(ty, format!("missing {k}")))
    };
    let (lib, ns, version, key, ctor) = (
        get("library")?,
        get("namespace")?,
        get("version")?,
        get("key")?,
        get("constructor")?,
    );
    let mut methods = vec![];
    let mut entries = vec![];
    let mut events = std::collections::BTreeSet::new();
    for member in &mut item.items {
        let ImplItem::Fn(method) = member else {
            continue;
        };
        let Some(pos) = method
            .attrs
            .iter()
            .position(|a| a.path().is_ident("method"))
        else {
            continue;
        };
        let marker = method.attrs.remove(pos);
        let mut id = None;
        let mut emits = vec![];
        let mut errors = vec![];
        marker.parse_nested_meta(|meta| {
            let value = meta.value()?.parse::<LitStr>()?;
            if meta.path.is_ident("id") && id.is_none() {
                id = Some(value);
            } else if meta.path.is_ident("emits") {
                events.insert(value.value());
                emits.push(value);
            } else if meta.path.is_ident("error") {
                errors.push(value);
            } else {
                return Err(meta.error("expected id, emits or error"));
            }
            Ok(())
        })?;
        let sig = &method.sig;
        let id = id.ok_or_else(|| syn::Error::new_spanned(sig, "missing method id"))?;
        let name = &sig.ident;
        let receiver = sig
            .receiver()
            .filter(|r| r.reference.is_some() && r.colon_token.is_none())
            .ok_or_else(|| syn::Error::new_spanned(sig, "expected &self or &mut self"))?;
        let write = receiver.mutability.is_some();
        if sig.asyncness.is_some()
            || sig.unsafety.is_some()
            || sig.abi.is_some()
            || sig.variadic.is_some()
            || !sig.generics.params.is_empty()
            || sig.generics.where_clause.is_some()
            || (!write && !emits.is_empty())
        {
            return Err(syn::Error::new_spanned(
                sig,
                "expected safe non-generic method, only &mut self can emit",
            ));
        }
        let mut args = sig.inputs.iter().skip(1);
        let collector = if emits.is_empty() {
            None
        } else {
            args.next_back().ok_or_else(|| {
                syn::Error::new_spanned(sig, "last argument must be &mut ObjectEvents")
            })?;
            Some(quote! {&mut __events})
        };
        let mut fields = vec![];
        let mut decode = vec![];
        for arg in args {
            let FnArg::Typed(p) = arg else { unreachable!() };
            let Pat::Ident(pat) = p.pat.as_ref() else {
                return Err(syn::Error::new_spanned(p, "expected named input"));
            };
            let key = pat.ident.to_string();
            let t = &p.ty;
            fields.push(quote! {scalar_field(#key,<#t as FrameCodec>::PORT_KIND)?});
            decode.push(quote!{<#t as FrameCodec>::from_frame_value(__args.next().ok_or(FrameError::UnexpectedEof)?)?});
        }
        let ret = match &sig.output {
            ReturnType::Default => quote! {()},
            ReturnType::Type(_, t) => quote! {#t},
        };
        let index = methods.len() + 1;
        methods.push(quote!{
            Method{id:#id.into(),receiver:if #write {Receiver::Write}else{Receiver::Read},
            inputs:vec![#(#fields),*], outputs:<#ret as NodeReturnV2>::output_descriptors().into_iter().map(|p|scalar_field(&p.name,p.kind)).collect::<Result<_,_>>()?,
            emits:vec![#(#emits.into()),*],errors:vec![#(#errors.into()),*]}
        });
        entries.push(quote!{
            NodeGuestEntryV2{
                contract:||Self::api().expect("invalid object API").nodes().expect("invalid layout").remove(#index),
                invoke:|bytes|invoke::<Self>(#index,bytes,|values|{
                    let mut __args=values.into_iter();
                    #[allow(unused_mut)]
                    let mut __object=Self::from_frame_value(__args.next().ok_or(FrameError::UnexpectedEof)?)?;
                    #[allow(unused_mut)]
                    let mut __events=ObjectEvents::new(&[#(#emits),*]);
                    let result=__object.#name(#(#decode,)* #collector).into_outcome();
                    __events.finish(result,if #write {Some(__object.into_frame_value())}else{None})
                })
            }
        });
    }
    Ok(quote! {
        #item
        const _:()={
            use ::cell_blueprint_function::{LibraryIdentity,node_v2::*,object::*};
            impl BlueprintObject for #ty {
                fn api()->Result<ObjectApi,FrameError>{
                    let api=ObjectApi{
                        library:LibraryIdentity{id:#lib.into(),namespace:#ns.parse().map_err(|_|FrameError::InvalidContract("namespace"))?,version:#version.into()},
                        key:#key.into(),constructor:#ctor.into(),fields:Self::fields()?,
                        events:vec![#(#events.into()),*],methods:vec![#(#methods),*],
                    };
                    api.nodes()?;
                    Ok(api)
                }
                const ENTRIES:&'static [NodeGuestEntryV2]=&[
                    NodeGuestEntryV2{
                        contract:||Self::api().expect("invalid object API").nodes().expect("invalid layout").remove(0),
                        invoke:|bytes|invoke::<Self>(0,bytes,|values|Ok(NodeCallOutcome::Ok(vec![Self::construct(values)?.into_frame_value()]))),
                    },
                    #(#entries),*
                ];
            }
        };
    })
}
