use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, ExprLit, ItemFn, Lit, Meta, Token};

#[derive(Default)]
struct WithTxArgs {
    db: Option<String>,
    propagation: Option<String>,
    timeout: Option<u64>,
}

impl Parse for WithTxArgs {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut args = Self::default();
        if input.is_empty() {
            return Ok(args);
        }

        let metas = Punctuated::<Meta, Token![,]>::parse_terminated(input)?;
        for meta in metas {
            let Meta::NameValue(nv) = meta else {
                return Err(syn::Error::new_spanned(
                    meta,
                    "expected key = value (e.g. db = \"billing\", propagation = \"requires_new\", timeout = 10)",
                ));
            };

            let key = nv
                .path
                .get_ident()
                .map(|i| i.to_string())
                .unwrap_or_default();

            match key.as_str() {
                "db" => {
                    let Expr::Lit(ExprLit {
                        lit: Lit::Str(s), ..
                    }) = &nv.value
                    else {
                        return Err(syn::Error::new_spanned(
                            &nv.value,
                            "expected string literal",
                        ));
                    };
                    args.db = Some(s.value());
                }
                "propagation" => {
                    let Expr::Lit(ExprLit {
                        lit: Lit::Str(s), ..
                    }) = &nv.value
                    else {
                        return Err(syn::Error::new_spanned(
                            &nv.value,
                            "expected string literal",
                        ));
                    };
                    let val = s.value().to_lowercase();
                    if val != "required" && val != "requires_new" {
                        return Err(syn::Error::new_spanned(
                            s,
                            "propagation must be \"required\" or \"requires_new\"",
                        ));
                    }
                    args.propagation = Some(val);
                }
                "timeout" => {
                    let Expr::Lit(ExprLit {
                        lit: Lit::Int(i), ..
                    }) = &nv.value
                    else {
                        return Err(syn::Error::new_spanned(
                            &nv.value,
                            "expected positive integer (seconds)",
                        ));
                    };
                    args.timeout = Some(i.base10_parse()?);
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        &nv.path,
                        "unknown argument; expected `db`, `propagation`, or `timeout`",
                    ));
                }
            }
        }
        Ok(args)
    }
}

pub fn expand_with_db(_attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut input_fn: ItemFn = syn::parse2(item)?;

    if input_fn.sig.asyncness.is_none() {
        return Err(syn::Error::new_spanned(
            input_fn.sig.fn_token,
            "#[with_db] requires an `async fn`",
        ));
    }

    let orig_block = &input_fn.block;

    input_fn.block = syn::parse_quote!({
        ::espr::db::DbManager::with_db(async move #orig_block).await
    });

    Ok(quote!(#input_fn))
}

pub fn expand_with_tx(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let args: WithTxArgs = syn::parse2(attr)?;
    let mut input_fn: ItemFn = syn::parse2(item)?;

    if input_fn.sig.asyncness.is_none() {
        return Err(syn::Error::new_spanned(
            input_fn.sig.fn_token,
            "#[with_tx] requires an `async fn`",
        ));
    }

    let fn_name = input_fn.sig.ident.to_string();
    let orig_block = &input_fn.block;

    let mut opts_tokens = quote! {
        ::espr::db::TxOptions::new(#fn_name)
    };

    if let Some(db) = args.db {
        opts_tokens = quote! { #opts_tokens.db(#db) };
    }
    if let Some(prop) = args.propagation {
        let prop_ident = if prop == "requires_new" {
            quote!(::espr::db::Propagation::RequiresNew)
        } else {
            quote!(::espr::db::Propagation::Required)
        };
        opts_tokens = quote! { #opts_tokens.propagation(#prop_ident) };
    }
    if let Some(secs) = args.timeout {
        opts_tokens = quote! { #opts_tokens.timeout(::std::time::Duration::from_secs(#secs)) };
    }

    input_fn.block = syn::parse_quote!({
        ::espr::db::DbManager::with_tx(
            #opts_tokens,
            || async move #orig_block,
        )
        .await
    });

    Ok(quote!(#input_fn))
}

pub fn expand_test_with_db(_attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut input_fn: ItemFn = syn::parse2(item)?;

    if input_fn.sig.asyncness.is_none() {
        return Err(syn::Error::new_spanned(
            input_fn.sig.fn_token,
            "#[db_test] requires an `async fn`",
        ));
    }

    let orig_block = &input_fn.block;

    input_fn.block = syn::parse_quote!({
        ::espr::db::DbManager::with_db(async move #orig_block).await
    });

    Ok(quote!(
        #[::tokio::test]
        #input_fn
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_expand_with_tx_parses_options() {
        let attr: TokenStream = quote!(db = "billing", propagation = "requires_new", timeout = 15);
        let item: TokenStream = quote!(
            async fn settle() -> Result<(), String> { Ok(()) }
        );

        let expanded = expand_with_tx(attr, item).expect("expansion should succeed");
        let code = expanded.to_string();
        assert!(code.contains(r#"TxOptions :: new ("settle")"#));
        assert!(code.contains(r#". db ("billing")"#));
        assert!(code.contains("RequiresNew"));
        assert!(code.contains("from_secs (15u64)"));
    }
}
