use std::sync::Arc;

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};

use super::JwtService;
use crate::app::Container;
use crate::app::auth::{AuthenticatedUser, session};

const INVALID_TOKEN: &str = "Invalid access token";

pub struct JwtUser(pub AuthenticatedUser);

pub(super) struct JwtClaims(pub espr::jwt::Claims);

pub(in crate::app::auth) fn authenticate(
    headers: &HeaderMap,
    jwt: Option<&JwtService>,
) -> Result<Option<AuthenticatedUser>, &'static str> {
    extract_claims(headers, jwt.map(|jwt| jwt.access.as_ref()))?
        .map(AuthenticatedUser::try_from)
        .transpose()
        .map_err(|_| INVALID_TOKEN)
}

impl FromRequestParts<Arc<Container>> for JwtUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<Container>,
    ) -> Result<Self, Self::Rejection> {
        <Self as OptionalFromRequestParts<Arc<Container>>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| bearer_rejection("Authentication required"))
    }
}

impl OptionalFromRequestParts<Arc<Container>> for JwtUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<Container>,
    ) -> Result<Option<Self>, Self::Rejection> {
        authenticate(&parts.headers, state.auth.jwt.as_ref())
            .map(|user| user.map(Self))
            .map_err(bearer_rejection)
    }
}

impl FromRequestParts<Arc<Container>> for JwtClaims {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<Container>,
    ) -> Result<Self, Self::Rejection> {
        <Self as OptionalFromRequestParts<Arc<Container>>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| bearer_rejection("Authentication required"))
    }
}

impl OptionalFromRequestParts<Arc<Container>> for JwtClaims {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<Container>,
    ) -> Result<Option<Self>, Self::Rejection> {
        extract_claims(
            &parts.headers,
            state.auth.jwt.as_ref().map(|jwt| jwt.access.as_ref()),
        )
        .map(|claims| claims.map(Self))
        .map_err(bearer_rejection)
    }
}

pub(in crate::app::auth) fn bearer_rejection(message: &'static str) -> Response {
    let mut response = crate::app::http::response::ApiResponse::<()>::from(
        crate::Error::new(crate::Code::Unauthorized, message).at(crate::here!()),
    )
    .into_response();
    response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    response
}

fn extract_claims(
    headers: &HeaderMap,
    service: Option<&espr::jwt::TokenService>,
) -> Result<Option<espr::jwt::Claims>, &'static str> {
    if headers.contains_key(session::HEADER) {
        return Err("Unexpected session credential");
    }
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let service = service.ok_or("JWT authentication disabled")?;
    if values.next().is_some() {
        return Err(INVALID_TOKEN);
    }
    let value = value.to_str().map_err(|_| INVALID_TOKEN)?;
    let (scheme, token) = value.split_once(' ').ok_or(INVALID_TOKEN)?;
    let token = token.trim_start_matches(' ');
    if !scheme.eq_ignore_ascii_case("Bearer")
        || token.is_empty()
        || token.bytes().any(|b| b.is_ascii_whitespace())
    {
        return Err(INVALID_TOKEN);
    }
    service.verify(token).map(Some).map_err(|_| INVALID_TOKEN)
}

#[cfg(test)]
mod tests {
    mod contract {
        use std::sync::Arc;

        use axum::body::{Body, to_bytes};
        use axum::http::{HeaderMap, HeaderValue, Request, StatusCode, header};
        use tower::ServiceExt as _;

        use super::super::{JwtClaims, JwtUser, extract_claims};

        #[test]
        fn optional_claims_can_be_used_as_a_handler_extractor() {
            async fn handler(_: Option<JwtClaims>) {}
            // Axum 핸들러에서 선택적 인증 추출기로 사용 가능하다.
            let _: axum::Router<Arc<crate::app::Container>> =
                axum::Router::new().route("/", axum::routing::get(handler));
        }

        #[test]
        fn optional_claims_only_accepts_valid_bearer_tokens() -> anyhow::Result<()> {
            let service = crate::test_support::jwt_service("test", "test", 900)?;
            let token = service.issue("user-1", Default::default())?.token;
            let mut headers = HeaderMap::new();
            // 헤더가 없는 요청은 익명 요청으로 처리한다.
            assert!(extract_claims(&headers, Some(&service)).unwrap().is_none());
            headers.insert(header::AUTHORIZATION, format!("bearer {token}").parse()?);
            // 유효한 토큰만 검증된 사용자 클레임을 반환한다.
            assert_eq!(
                extract_claims(&headers, Some(&service))
                    .unwrap()
                    .unwrap()
                    .sub,
                "user-1"
            );
            for value in [
                "Basic abc",
                "Bearer",
                "Bearer ",
                "Bearer invalid",
                "Bearer a b",
            ] {
                headers.insert(header::AUTHORIZATION, HeaderValue::from_str(value)?);
                assert!(extract_claims(&headers, Some(&service)).is_err(), "{value}");
            }
            headers.insert(header::AUTHORIZATION, format!("Bearer {token}").parse()?);
            headers.append(
                header::AUTHORIZATION,
                HeaderValue::from_static("Bearer invalid"),
            );
            // 중복 인증 헤더는 하나를 임의로 선택하지 않고 거부한다.
            assert!(extract_claims(&headers, Some(&service)).is_err());
            Ok(())
        }
        async fn user_claims_router(
            context: &crate::test_support::TestContext,
        ) -> anyhow::Result<(axum::Router, Arc<crate::app::Container>)> {
            let container = std::sync::Arc::new(context.container().await?);

            async fn required(user: JwtUser) -> String { user.0.id.to_string() }
            async fn optional(user: Option<JwtUser>) -> String {
                user.map_or_else(|| "anonymous".into(), |user| user.0.id.to_string())
            }
            let router = axum::Router::new()
                .route("/required", axum::routing::get(required))
                .route("/optional", axum::routing::get(optional))
                .with_state(Arc::clone(&container));
            Ok((router, container))
        }

        #[tokio::test]
        async fn user_claims_without_header_are_required_or_anonymous() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(1, |context| async move {
                let (router, _) = user_claims_router(&context).await?;
                let required = router
                    .clone()
                    .oneshot(Request::builder().uri("/required").body(Body::empty())?)
                    .await?;
                // 필수 추출은 인증이 없으면 Bearer 챌린지와 401을 반환한다.
                assert_eq!(required.status(), StatusCode::UNAUTHORIZED);
                assert_eq!(required.headers()[header::WWW_AUTHENTICATE], "Bearer");

                let optional = router
                    .oneshot(Request::builder().uri("/optional").body(Body::empty())?)
                    .await?;
                // 선택 추출은 인증이 없으면 익명으로 처리한다.
                assert_eq!(optional.status(), StatusCode::OK);
                assert_eq!(
                    to_bytes(optional.into_body(), 4096).await?.as_ref(),
                    b"anonymous"
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn user_claims_extractors_accept_matching_user() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(1, |context| async move {
                let (router, container) = user_claims_router(&context).await?;
                let user = serde_json::json!({"id": 42, "status": "active"});
                let token = container
                    .test_jwt()
                    .access
                    .issue("42", user.as_object().unwrap().clone())?
                    .token;
                for path in ["/required", "/optional"] {
                    let response = router
                        .clone()
                        .oneshot(
                            Request::builder()
                                .uri(path)
                                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                                .body(Body::empty())?,
                        )
                        .await?;
                    // 두 추출기 모두 검증된 사용자 ID를 전달한다.
                    assert_eq!(response.status(), StatusCode::OK, "{path}");
                    assert_eq!(
                        to_bytes(response.into_body(), 4096).await?.as_ref(),
                        b"42",
                        "{path}"
                    );
                }
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn user_claims_extractors_reject_invalid_tokens_and_user_claims() -> anyhow::Result<()>
        {
            crate::test_support::TestContext::run(1, |context| async move {
                let (router, container) = user_claims_router(&context).await?;
                for (subject, user) in [
                    ("43", serde_json::json!({"id": 42, "status": "active"})),
                    ("42", serde_json::json!({})),
                    ("42", serde_json::json!({"id": 42, "status": "unknown"})),
                    ("42", serde_json::json!({"id": "42", "status": "active"})),
                ] {
                    let token = container
                        .test_jwt()
                        .access
                        .issue(subject, user.as_object().unwrap().clone())?
                        .token;
                    for path in ["/required", "/optional"] {
                        let response = router
                            .clone()
                            .oneshot(
                                Request::builder()
                                    .uri(path)
                                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                                    .body(Body::empty())?,
                            )
                            .await?;
                        // 불일치하거나 잘못된 사용자 클레임은 Bearer 챌린지와
                        // 401을 반환한다.
                        assert_eq!(
                            response.status(),
                            StatusCode::UNAUTHORIZED,
                            "{path}: {user}"
                        );
                        assert_eq!(
                            response.headers()[header::WWW_AUTHENTICATE],
                            "Bearer",
                            "{path}: {user}"
                        );
                    }
                }
                for path in ["/required", "/optional"] {
                    let response = router
                        .clone()
                        .oneshot(
                            Request::builder()
                                .uri(path)
                                .header(header::AUTHORIZATION, "Bearer invalid")
                                .body(Body::empty())?,
                        )
                        .await?;
                    // 잘못된 토큰은 Bearer 챌린지와 401을 반환한다.
                    assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
                    assert_eq!(
                        response.headers()[header::WWW_AUTHENTICATE],
                        "Bearer",
                        "{path}"
                    );
                }
                Ok(())
            })
            .await
        }
    }
}
