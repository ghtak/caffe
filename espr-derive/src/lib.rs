mod db;

use proc_macro::TokenStream;
use quote::quote;
use syn::{DeriveInput, parse_macro_input};

/// 검증 규칙이 없는 타입에 성공하는 `Validate` 구현을 생성합니다.
#[proc_macro_derive(Validate)]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let name = &input.ident;
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();

    quote! {
        impl #impl_generics ::espr::validate::Validate for #name #type_generics #where_clause {
            type Error = ::core::convert::Infallible;

            fn validate(&self) -> ::core::result::Result<(), Self::Error> {
                Ok(())
            }
        }
    }
    .into()
}

/// DB 커넥션 공유 컨텍스트를 여는 어트리뷰트 매크로
///
/// 내부에서 `TxGuard::begin()`으로 트랜잭션 구간을 세밀하게 나눌 때 사용합니다.
/// 같은 컨텍스트에서 DB 작업은 순차 실행해야 합니다. `join!`, `try_join!`,
/// `select!` 등으로 연결·트랜잭션 사용 범위를 겹치는 실행은 지원하지 않습니다.
/// `tokio::spawn`에는 컨텍스트가 자동 전파되지 않습니다.
#[proc_macro_attribute]
pub fn with_db(attr: TokenStream, item: TokenStream) -> TokenStream {
    db::expand_with_db(attr.into(), item.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// DB 컨텍스트 보장 + 트랜잭션 시작 + 자동 커밋/롤백을 한 번에 처리하는 매크로
///
/// 사용 예시:
/// - `#[with_tx]`
/// - `#[with_tx(db = "billing", propagation = "requires_new", timeout = 15)]`
///
/// 같은 컨텍스트의 DB 작업을 병렬 분기로 실행하지 마세요.
/// `join!`, `try_join!`, `select!` 등으로 연결·트랜잭션 사용 범위를 겹치는
/// 실행은 지원하지 않으며, `tokio::spawn`에는 컨텍스트가 자동 전파되지
/// 않습니다.
#[proc_macro_attribute]
pub fn with_tx(attr: TokenStream, item: TokenStream) -> TokenStream {
    db::expand_with_tx(attr.into(), item.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// #[tokio::test]와 #[with_db]를 결합한 통합 테스트 전용 매크로
#[proc_macro_attribute]
pub fn test_with_db(attr: TokenStream, item: TokenStream) -> TokenStream {
    db::expand_test_with_db(attr.into(), item.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}
