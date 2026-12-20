#![forbid(unsafe_code)]

mod expand;
mod model;
mod naming;

use proc_macro::TokenStream;

#[proc_macro_attribute]
pub fn remote(attribute: TokenStream, item: TokenStream) -> TokenStream {
    expand::remote(attribute.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
