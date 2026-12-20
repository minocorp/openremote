use proc_macro2::Ident;
use syn::{
    FnArg, GenericArgument, ItemTrait, Pat, Path, PathArguments, ReturnType, Signature, TraitItem, Type,
    TypeParamBound, Visibility, parse_quote, spanned::Spanned,
};

use crate::naming::{module_name, variant_name};

pub(crate) struct Service {
    pub(crate) trait_ident: Ident,
    pub(crate) visibility: Visibility,
    pub(crate) module: Ident,
    pub(crate) methods: Vec<Method>,
}

pub(crate) struct Method {
    pub(crate) signature: Signature,
    pub(crate) variant: Ident,
    pub(crate) mutable: bool,
    pub(crate) arguments: Vec<Argument>,
    pub(crate) output: Output,
}

pub(crate) struct Argument {
    pub(crate) ident: Ident,
    pub(crate) passing: Passing,
}

pub(crate) enum Passing {
    Owned(Type),
    Borrowed(Type),
    Callback(Path),
}

pub(crate) enum Output {
    Unit,
    Value(Type),
    Fallible(Type),
}

impl Service {
    pub(crate) fn parse(item: &ItemTrait) -> syn::Result<Self> {
        if !item.generics.params.is_empty() || item.generics.where_clause.is_some() {
            return Err(syn::Error::new(
                item.generics.span(),
                "#[remote] traits cannot be generic",
            ));
        }
        let methods = item
            .items
            .iter()
            .map(Method::parse)
            .collect::<syn::Result<Vec<_>>>()?;
        if methods.is_empty() {
            return Err(syn::Error::new(
                item.ident.span(),
                "#[remote] traits need at least one method",
            ));
        }
        Ok(Self {
            trait_ident: item.ident.clone(),
            visibility: item.vis.clone(),
            module: module_name(&item.ident),
            methods,
        })
    }

    pub(crate) fn exclusive(&self) -> bool {
        self.methods.iter().any(|method| method.mutable)
    }

    pub(crate) fn returning(&self) -> impl Iterator<Item = (&Method, &Type)> {
        self.methods
            .iter()
            .filter_map(|method| method.output.returned().map(|returned| (method, returned)))
    }

    pub(crate) fn takes_callbacks(&self) -> bool {
        self.methods
            .iter()
            .flat_map(|method| &method.arguments)
            .any(Argument::is_callback)
    }
}

impl Method {
    fn parse(item: &TraitItem) -> syn::Result<Self> {
        let TraitItem::Fn(function) = item else {
            return Err(syn::Error::new(
                item.span(),
                "#[remote] traits can only contain methods",
            ));
        };
        let signature = &function.sig;
        if !signature.generics.params.is_empty() || signature.generics.where_clause.is_some() {
            return Err(syn::Error::new(
                signature.generics.span(),
                "#[remote] methods cannot be generic",
            ));
        }
        if signature.constness.is_some()
            || signature.asyncness.is_some()
            || signature.unsafety.is_some()
            || signature.abi.is_some()
            || signature.variadic.is_some()
        {
            return Err(syn::Error::new(
                signature.span(),
                "#[remote] methods must be plain synchronous functions",
            ));
        }
        let mut inputs = signature.inputs.iter();
        let mutable = receiver_mutability(inputs.next(), signature)?;
        Ok(Self {
            signature: signature.clone(),
            variant: variant_name(&signature.ident),
            mutable,
            arguments: inputs.map(Argument::parse).collect::<syn::Result<_>>()?,
            output: Output::parse(&signature.output),
        })
    }
}

fn receiver_mutability(first: Option<&FnArg>, signature: &Signature) -> syn::Result<bool> {
    match first {
        Some(FnArg::Receiver(receiver)) if receiver.reference.is_some() && receiver.colon_token.is_none() => {
            Ok(receiver.mutability.is_some())
        }
        _ => Err(syn::Error::new(
            signature.span(),
            "#[remote] methods take &self or &mut self",
        )),
    }
}

impl Argument {
    fn parse(input: &FnArg) -> syn::Result<Self> {
        let FnArg::Typed(typed) = input else {
            return Err(syn::Error::new(
                input.span(),
                "#[remote] methods take one receiver",
            ));
        };
        let Pat::Ident(pattern) = typed.pat.as_ref() else {
            return Err(syn::Error::new(
                typed.pat.span(),
                "#[remote] arguments need plain names",
            ));
        };
        Ok(Self {
            ident: pattern.ident.clone(),
            passing: Passing::of(&typed.ty)?,
        })
    }

    pub(crate) fn is_callback(&self) -> bool {
        matches!(self.passing, Passing::Callback(_))
    }
}

impl Passing {
    pub(crate) fn of(ty: &Type) -> syn::Result<Self> {
        match ty {
            Type::Reference(reference) if reference.mutability.is_some() => Err(syn::Error::new(
                ty.span(),
                "#[remote] cannot send a mutable reference",
            )),
            Type::Reference(reference) => Ok(Self::Borrowed(owned_form(&reference.elem))),
            _ => Ok(callback_module(ty).map_or_else(|| Self::Owned(ty.clone()), Self::Callback)),
        }
    }
}

fn owned_form(borrowed: &Type) -> Type {
    match borrowed {
        Type::Slice(slice) => {
            let element = &slice.elem;
            parse_quote!(::std::vec::Vec<#element>)
        }
        Type::Path(path) if path.qself.is_none() && path.path.is_ident("str") => {
            parse_quote!(::std::string::String)
        }
        other => other.clone(),
    }
}

fn callback_module(ty: &Type) -> Option<Path> {
    let Type::Path(boxed) = ty else { return None };
    let last = boxed
        .path
        .segments
        .last()
        .filter(|segment| segment.ident == "Box")?;
    let PathArguments::AngleBracketed(arguments) = &last.arguments else {
        return None;
    };
    let mut arguments = arguments.args.iter();
    let (Some(GenericArgument::Type(Type::TraitObject(object))), None) = (arguments.next(), arguments.next())
    else {
        return None;
    };
    let mut traits = object.bounds.iter().filter_map(|bound| match bound {
        TypeParamBound::Trait(bound) if !is_marker(&bound.path) => Some(&bound.path),
        _ => None,
    });
    match (traits.next(), traits.next()) {
        (Some(path), None) => Some(remote_module_of(path)),
        _ => None,
    }
}

fn is_marker(path: &Path) -> bool {
    path.segments
        .last()
        .is_some_and(|segment| segment.ident == "Send" || segment.ident == "Sync")
}

fn remote_module_of(trait_path: &Path) -> Path {
    let mut module = trait_path.clone();
    if let Some(last) = module.segments.last_mut() {
        last.ident = module_name(&last.ident);
        last.arguments = PathArguments::None;
    }
    module
}

impl Output {
    fn parse(output: &ReturnType) -> Self {
        match output {
            ReturnType::Default => Self::Unit,
            ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::Tuple(tuple) if tuple.elems.is_empty()) => {
                Self::Unit
            }
            ReturnType::Type(_, ty) if is_result(ty) => Self::Fallible(ty.as_ref().clone()),
            ReturnType::Type(_, ty) => Self::Value(ty.as_ref().clone()),
        }
    }

    pub(crate) fn returned(&self) -> Option<&Type> {
        match self {
            Self::Unit => None,
            Self::Value(ty) | Self::Fallible(ty) => Some(ty),
        }
    }
}

fn is_result(ty: &Type) -> bool {
    matches!(ty, Type::Path(path) if path.path.segments.last().is_some_and(|segment| segment.ident == "Result"))
}

#[cfg(test)]
mod tests {
    use quote::ToTokens;

    use super::*;

    fn passing(ty: &str) -> String {
        match Passing::of(&syn::parse_str(ty).unwrap()).unwrap() {
            Passing::Owned(ty) => format!("owned {}", ty.to_token_stream()),
            Passing::Borrowed(ty) => format!("borrowed {}", ty.to_token_stream()),
            Passing::Callback(path) => format!("callback {}", path.to_token_stream()),
        }
    }

    fn service(source: &str) -> syn::Result<Service> {
        Service::parse(&syn::parse_str(source).unwrap())
    }

    fn error(source: &str) -> String {
        service(source).err().map_or_default(|error| error.to_string())
    }

    #[test]
    fn arguments_cross_as_owned_values_and_callbacks_as_handles() {
        let cases = [
            ("u32", "owned u32"),
            ("Vec < Rect >", "owned Vec < Rect >"),
            ("&HostInput", "borrowed HostInput"),
            ("&'a Arrangement", "borrowed Arrangement"),
            ("&str", "borrowed :: std :: string :: String"),
            ("&[Rect]", "borrowed :: std :: vec :: Vec < Rect >"),
            ("Box<dyn StreamSink>", "callback stream_sink_remote"),
            ("Box<dyn StreamSink + Send>", "callback stream_sink_remote"),
            (
                "std::boxed::Box<dyn crate::backend::ClipboardProvider>",
                "callback crate :: backend :: clipboard_provider_remote",
            ),
            ("Box<u8>", "owned Box < u8 >"),
            ("Box<dyn Fn() + Send>", "callback fn_remote"),
        ];
        for (ty, expected) in cases {
            assert_eq!(passing(ty), expected, "{ty}");
        }
    }

    #[test]
    fn unit_results_and_values_are_told_apart() {
        let parsed = service(
            "trait Probe { fn a(&self); fn b(&self) -> (); fn c(&self) -> Result<u8, E>; fn d(&self) -> u8; }",
        )
        .unwrap();
        let kinds: Vec<&str> = parsed
            .methods
            .iter()
            .map(|method| match method.output {
                Output::Unit => "unit",
                Output::Value(_) => "value",
                Output::Fallible(_) => "fallible",
            })
            .collect();
        assert_eq!(kinds, ["unit", "unit", "fallible", "value"]);
        assert_eq!(parsed.returning().count(), 2);
    }

    #[test]
    fn a_single_mutable_receiver_makes_the_service_exclusive() {
        assert!(
            !service("trait Sink { fn a(&self); fn b(&self); }")
                .unwrap()
                .exclusive()
        );
        assert!(
            service("trait Backend { fn a(&self); fn b(&mut self); }")
                .unwrap()
                .exclusive()
        );
    }

    #[test]
    fn callbacks_are_detected_across_methods() {
        assert!(
            service("trait A { fn a(&self, s: Box<dyn Sink>); }")
                .unwrap()
                .takes_callbacks()
        );
        assert!(
            !service("trait A { fn a(&self, s: u8); }")
                .unwrap()
                .takes_callbacks()
        );
    }

    #[test]
    fn unsupported_shapes_are_rejected_with_a_reason() {
        let cases = [
            ("trait A<T> { fn a(&self); }", "cannot be generic"),
            ("trait A { type B; fn a(&self); }", "can only contain methods"),
            ("trait A { fn a<T>(&self, t: T); }", "methods cannot be generic"),
            ("trait A { async fn a(&self); }", "plain synchronous"),
            ("trait A { fn a(self); }", "&self or &mut self"),
            ("trait A { fn a(); }", "&self or &mut self"),
            ("trait A { fn a(self: Box<Self>); }", "&self or &mut self"),
            ("trait A { fn a(&self, b: &mut u8); }", "mutable reference"),
            ("trait A {}", "at least one method"),
        ];
        for (source, reason) in cases {
            assert!(error(source).contains(reason), "{source}: {}", error(source));
        }
    }
}
