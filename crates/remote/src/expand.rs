use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use syn::{ItemTrait, LitStr, Visibility, parse_quote};

use crate::model::{Argument, Method, Output, Passing, Service};

const SERDE_CRATE: &str = "::openremote_media::remote::serde";

pub(crate) fn remote(attribute: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    if !attribute.is_empty() {
        return Err(syn::Error::new_spanned(attribute, "#[remote] takes no arguments"));
    }
    let item: ItemTrait = syn::parse2(item)?;
    let module = module(&Service::parse(&item)?);
    Ok(quote! { #item #module })
}

fn runtime() -> TokenStream {
    quote!(::openremote_media::remote)
}

fn module(service: &Service) -> TokenStream {
    let visibility = &service.visibility;
    let module = &service.module;
    let inner = inner_visibility(visibility);
    let request = request_enum(service, &inner);
    let response = response_enum(service, &inner);
    let client = client(service, &inner);
    let dispatch = dispatch(service, &inner);
    let servant = servant(service, &inner);
    quote! {
        #visibility mod #module {
            use super::*;
            #request
            #response
            #client
            #dispatch
            #servant
        }
    }
}

fn inner_visibility(visibility: &Visibility) -> Visibility {
    match visibility {
        Visibility::Public(_) => visibility.clone(),
        Visibility::Inherited => parse_quote!(pub(super)),
        Visibility::Restricted(restricted) => {
            let path = &restricted.path;
            let first = path.segments.first().map(|segment| segment.ident.to_string());
            match first.as_deref() {
                Some("crate") => visibility.clone(),
                Some("self") => {
                    let rest = path.segments.iter().skip(1);
                    parse_quote!(pub(in super #(::#rest)*))
                }
                _ => parse_quote!(pub(in super::#path)),
            }
        }
    }
}

fn serde_attributes() -> TokenStream {
    let runtime = runtime();
    let serde_crate = LitStr::new(SERDE_CRATE, Span::call_site());
    quote! {
        #[derive(Debug, #runtime::serde::Serialize, #runtime::serde::Deserialize)]
        #[serde(crate = #serde_crate)]
    }
}

fn request_enum(service: &Service, visibility: &Visibility) -> TokenStream {
    let variants = service.methods.iter().map(|method| {
        let variant = &method.variant;
        let fields = method.arguments.iter().map(|argument| {
            let ident = &argument.ident;
            let ty = wire_type(&argument.passing);
            quote!(#ident: #ty)
        });
        if method.arguments.is_empty() {
            quote!(#variant)
        } else {
            quote!(#variant { #(#fields),* })
        }
    });
    let attributes = serde_attributes();
    quote! {
        #attributes
        #visibility enum Request { #(#variants),* }
    }
}

fn wire_type(passing: &Passing) -> TokenStream {
    let runtime = runtime();
    match passing {
        Passing::Owned(ty) | Passing::Borrowed(ty) => quote!(#ty),
        Passing::Callback(_) => quote!(#runtime::Handle),
    }
}

fn response_enum(service: &Service, visibility: &Visibility) -> TokenStream {
    let variants = service.returning().map(|(method, returned)| {
        let variant = &method.variant;
        quote!(#variant(#returned))
    });
    let attributes = serde_attributes();
    quote! {
        #attributes
        #visibility enum Response { #(#variants),* }
    }
}

fn client(service: &Service, visibility: &Visibility) -> TokenStream {
    let runtime = runtime();
    let trait_ident = &service.trait_ident;
    let several_responses = service.returning().nth(1).is_some();
    let methods = service
        .methods
        .iter()
        .map(|method| client_method(method, several_responses));
    quote! {
        #[derive(Debug)]
        #visibility struct Client {
            proxy: #runtime::Proxy,
        }

        impl Client {
            #visibility fn new(proxy: #runtime::Proxy) -> Self {
                Self { proxy }
            }
        }

        impl #trait_ident for Client {
            #(#methods)*
        }
    }
}

fn client_method(method: &Method, several_responses: bool) -> TokenStream {
    let runtime = runtime();
    let signature = &method.signature;
    let variant = &method.variant;
    let exports = method
        .arguments
        .iter()
        .filter_map(|argument| match &argument.passing {
            Passing::Callback(module) => {
                let ident = &argument.ident;
                Some(quote!(let #ident = self.proxy.export(#module::servant(#ident));))
            }
            Passing::Owned(_) | Passing::Borrowed(_) => None,
        });
    let request = request_value(method);
    let body = match &method.output {
        Output::Unit => quote!(self.proxy.post(&#request);),
        Output::Value(_) => quote! {
            match self.proxy.call(&#request) {
                ::core::result::Result::Ok(Response::#variant(returned)) => returned,
                _ => ::core::default::Default::default(),
            }
        },
        Output::Fallible(_) => {
            let mismatch = several_responses.then(|| {
                quote! {
                    ::core::result::Result::Ok(_) => ::core::result::Result::Err(
                        ::core::convert::From::from(#runtime::TransportError::Malformed),
                    ),
                }
            });
            quote! {
                match self.proxy.call(&#request) {
                    ::core::result::Result::Ok(Response::#variant(returned)) => returned,
                    #mismatch
                    ::core::result::Result::Err(error) => {
                        ::core::result::Result::Err(::core::convert::From::from(error))
                    }
                }
            }
        }
    };
    quote! {
        #signature {
            #(#exports)*
            #body
        }
    }
}

fn request_value(method: &Method) -> TokenStream {
    let variant = &method.variant;
    if method.arguments.is_empty() {
        return quote!(Request::#variant);
    }
    let fields = method.arguments.iter().map(|argument| {
        let ident = &argument.ident;
        match argument.passing {
            Passing::Borrowed(_) => quote!(#ident: ::std::borrow::ToOwned::to_owned(#ident)),
            Passing::Owned(_) | Passing::Callback(_) => quote!(#ident),
        }
    });
    quote!(Request::#variant { #(#fields),* })
}

fn dispatch(service: &Service, visibility: &Visibility) -> TokenStream {
    let runtime = runtime();
    let trait_ident = &service.trait_ident;
    let receiver = if service.exclusive() {
        quote!(&mut T)
    } else {
        quote!(&T)
    };
    let endpoint = if service.takes_callbacks() {
        format_ident!("endpoint")
    } else {
        format_ident!("_endpoint")
    };
    let arms = service
        .methods
        .iter()
        .map(|method| dispatch_arm(method, &endpoint));
    quote! {
        #visibility fn dispatch<T: #trait_ident + ?Sized>(
            target: #receiver,
            request: Request,
            #endpoint: &#runtime::Endpoint,
        ) -> ::core::option::Option<Response> {
            match request {
                #(#arms)*
            }
        }
    }
}

fn dispatch_arm(method: &Method, endpoint: &Ident) -> TokenStream {
    let variant = &method.variant;
    let ident = &method.signature.ident;
    let bindings: Vec<_> = (0..method.arguments.len())
        .map(|index| format_ident!("argument{index}"))
        .collect();
    let fields = method.arguments.iter().zip(&bindings).map(|(argument, binding)| {
        let field = &argument.ident;
        quote!(#field: #binding)
    });
    let pattern = if method.arguments.is_empty() {
        quote!(Request::#variant)
    } else {
        quote!(Request::#variant { #(#fields),* })
    };
    let values = method
        .arguments
        .iter()
        .zip(&bindings)
        .map(|(argument, binding)| call_value(argument, binding, endpoint));
    let call = quote!(target.#ident(#(#values),*));
    match method.output {
        Output::Unit => quote! {
            #pattern => {
                #call;
                ::core::option::Option::None
            }
        },
        Output::Value(_) | Output::Fallible(_) => quote! {
            #pattern => ::core::option::Option::Some(Response::#variant(#call)),
        },
    }
}

fn call_value(argument: &Argument, binding: &Ident, endpoint: &Ident) -> TokenStream {
    match &argument.passing {
        Passing::Owned(_) => quote!(#binding),
        Passing::Borrowed(_) => quote!(&#binding),
        Passing::Callback(module) => {
            quote!(::std::boxed::Box::new(#module::Client::new(#endpoint.import(#binding))))
        }
    }
}

fn servant(service: &Service, visibility: &Visibility) -> TokenStream {
    let runtime = runtime();
    let trait_ident = &service.trait_ident;
    let adapter = if service.exclusive() {
        format_ident!("exclusive")
    } else {
        format_ident!("shared")
    };
    quote! {
        #visibility fn servant<T: #trait_ident + ?Sized + 'static>(
            target: ::std::boxed::Box<T>,
        ) -> ::std::boxed::Box<dyn #runtime::Servant> {
            #runtime::#adapter(target, dispatch::<T>)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expanded(source: &str) -> syn::File {
        syn::parse2(remote(TokenStream::new(), source.parse().unwrap()).unwrap()).unwrap()
    }

    fn generated_module(source: &str) -> syn::ItemMod {
        expanded(source)
            .items
            .into_iter()
            .find_map(|item| match item {
                syn::Item::Mod(module) => Some(module),
                _ => None,
            })
            .unwrap()
    }

    fn item_names(module: &syn::ItemMod) -> Vec<String> {
        let (_, items) = module.content.as_ref().unwrap();
        items
            .iter()
            .filter_map(|item| match item {
                syn::Item::Enum(item) => Some(item.ident.to_string()),
                syn::Item::Struct(item) => Some(item.ident.to_string()),
                syn::Item::Fn(item) => Some(item.sig.ident.to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_trait_is_kept_and_a_sibling_module_is_added() {
        let file = expanded("pub trait Pinger: Send { fn ping(&mut self, count: u32) -> u32; }");
        assert!(matches!(&file.items[0], syn::Item::Trait(item) if item.ident == "Pinger"));
        let module = generated_module("pub trait Pinger: Send { fn ping(&mut self, count: u32) -> u32; }");
        assert_eq!(module.ident, "pinger_remote");
        assert!(matches!(module.vis, Visibility::Public(_)));
        assert_eq!(
            item_names(&module),
            ["Request", "Response", "Client", "dispatch", "servant"]
        );
    }

    #[test]
    fn generated_items_are_exactly_as_visible_as_the_trait() {
        let cases = [
            ("pub trait A { fn a(&self); }", "pub"),
            ("pub(crate) trait A { fn a(&self); }", "pub (crate)"),
            ("trait A { fn a(&self); }", "pub (super)"),
            ("pub(super) trait A { fn a(&self); }", "pub (in super :: super)"),
            ("pub(in crate::x) trait A { fn a(&self); }", "pub (in crate :: x)"),
        ];
        for (source, visibility) in cases {
            let module = generated_module(source);
            let (_, items) = module.content.as_ref().unwrap();
            let syn::Item::Enum(request) = &items[1] else {
                panic!("{source}")
            };
            assert_eq!(
                quote::ToTokens::to_token_stream(&request.vis).to_string(),
                visibility,
                "{source}"
            );
        }
    }

    #[test]
    fn exclusive_services_dispatch_through_a_lock_and_shared_ones_do_not() {
        let exclusive =
            quote::ToTokens::to_token_stream(&generated_module("trait A { fn a(&mut self); }")).to_string();
        let shared =
            quote::ToTokens::to_token_stream(&generated_module("trait A { fn a(&self); }")).to_string();
        assert!(exclusive.contains("remote :: exclusive"));
        assert!(exclusive.contains("target : & mut T"));
        assert!(shared.contains("remote :: shared"));
        assert!(shared.contains("target : & T"));
    }

    #[test]
    fn arguments_are_rejected_when_the_attribute_has_any() {
        let error = remote(
            quote!(fast),
            quote!(
                trait A {
                    fn a(&self);
                }
            ),
        )
        .err()
        .unwrap();
        assert!(error.to_string().contains("no arguments"));
    }
}
