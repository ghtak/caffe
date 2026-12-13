# Conbira Rust 모듈 구조 및 구현 관례

신규 기능·도메인 모듈 추가 시 임의의 수평 레이어(`controllers/`, `models/`, `dto/`, `services/` 등)를 만들지 않고 아래 구조를 따른다.

## 1. 크레이트 및 앱 레이아웃

```text
conbira/src/
├── lib.rs              # here! 매크로, pub mod {app, config, error, option}, pub use Error/Code/Result
├── main.rs / cli/      # 바이너리 진입점 및 CLI(migration 등)
├── config.rs           # 최상위 Config (도메인별 Config 조합)
├── error.rs            # Code, Error, Result, ResultExt (map_err_internal, map_err_code)
├── test_support.rs     # #[cfg(test)] 공통 테스트 컨테이너·DB 설정
└── app/
    ├── mod.rs          # 도메인 모듈 선언, pub use container::*
    ├── container.rs    # Container 및 도메인별 의존성 조립
    ├── db.rs           # PostgreSQL 타입 별칭과 DatabaseExt, TxExt
    ├── http.rs         # router(Arc<Container>)에서 /api/<domain> nest 마운트
    ├── http/
    │   ├── extract.rs  # ApiJson, ApiQuery, ApiPath
    │   └── response.rs # ApiResult<T>, ApiResponse<T>
    └── <domain>/       # 도메인 단위 수직 슬라이스 (auth, board, file_asset, rbac, sample 등)
```

## 2. 도메인 모듈 표준 구조 (`src/app/<domain>/`)

도메인 규모에 따라 단일 파일 또는 하위 디렉토리로 구성한다.

```text
src/app/<domain>/
├── mod.rs              # 하위 모듈 선언, pub fn router() -> axum::Router<Arc<Container>>
├── entity.rs           # 엔터티·상태 enum·도메인 불변식 검증 (sqlx::FromRow, serde::Serialize)
├── repository.rs       # 단일 파일 또는 repository/*.rs (DB 접근 전담)
├── usecase.rs          # <Domain>UseCases 생성 및 Axum FromRef 구현
├── feature/            # 비공개(mod feature;). 유스케이스별 1파일 (<action>.rs)
│   ├── mod.rs
│   └── <action>.rs     # UseCase 구조체, 실행 입력, endpoint 모듈
├── <name>.rs           # 선택. 기능 이름으로 구분한 공유 모듈 (예: password_hash.rs)
├── <name>/             # 선택. 여러 파일로 나눈 기능 모듈 (예: jwt/, session/)
├── config.rs           # 선택. 도메인 설정 구조체
├── <port>.rs           # 선택. 외부 시스템·도메인 간 경계 포트/어댑터 (예: s3.rs, access.rs)
└── tests/              # 선택. 도메인 통합/HTTP 테스트 (또는 각 파일 내 #[cfg(test)])
```

### 공유 기능의 위치

- 여러 유스케이스가 쓰는 정책이나 외부 연동은 소유 도메인 바로 아래에 기능 이름으로 둔다. 타입명이 `Service`로 끝나거나 호출자가 여러 곳이라는 이유만으로 `service/` 디렉터리를 만들지 않는다.
- 한 기능의 설정, HTTP 처리, 저장소 등을 따로 살펴볼 필요가 생기면 같은 이름의 디렉터리로 확장한다. 한 모듈의 주요 동작을 함께 읽는 편이 명확하면 그 안에 `service.rs`를 둘 수 있다. 예를 들어 `auth/jwt/service.rs`는 토큰 발급·갱신·로그아웃을 모은다.

인증 도메인의 주요 파일은 다음과 같다.

```text
src/app/auth/
├── mod.rs              # 인증 설정과 활성화한 방식별 라우트 조립
├── google_oidc.rs      # GoogleOidcService와 설정
├── password_hash.rs    # PasswordHashService와 설정
├── feature/            # 로그인 신원 확인과 사용자 관리
├── jwt/
│   ├── api.rs          # JSON으로 리프레시 토큰 전달
│   ├── web.rs          # 쿠키로 리프레시 토큰 전달
│   ├── service.rs      # JwtService
│   └── repository/     # 리프레시 토큰 저장소
└── session/
    ├── api.rs          # 로그인, 사용자 조회, 로그아웃
    ├── id.rs           # 세션 ID 생성·파싱과 캐시 키 계산
    └── service.rs      # SessionService
```

### `mod.rs` 규칙
- `mod feature;`로 기능 구현을 감추고 `pub mod usecase;`로 도메인 조립 모듈을 공개한다.
- CLI 등 외부 호출자가 필요한 기능만 재노출한다. 예를 들어 `auth/mod.rs`는 `pub use feature::user_create_local;`을 선언한다.
- 도메인 라우터에서 일반 기능은 `feature::<action>::endpoint::handler`에 연결한다. 자체 라우터가 있는 하위 모듈은 `auth/mod.rs`의 `jwt`, `session`처럼 `nest`로 연결한다. 새 도메인은 `app/http.rs`에서 공개 API 경로에 맞춰 마운트한다.

## 3. 기능 구현과 의존성 조립

### `feature/<action>.rs` — 실행 책임
- 파일명은 `<자원>_<동작>.rs` 형식을 따른다. 기능명은 모듈이 표현하고 파일 최상위에 `#[derive(Clone)] pub struct UseCase`와 `impl UseCase`를 둔다.
- `new`에서 DB, 서비스 등 실행 간 공유할 의존성만 받는다. `Arc<Database>` 등 저비용으로 복제할 수 있는 핸들을 보관한다. `UseCase`에 전체 `Container`를 전달하지 않는다.
- `execute(&self, ...)`는 요청마다 달라지는 값을 받아 `crate::Result<T>`를 반환한다. 여러 값을 묶을 때는 파일 최상위에 `Command` 또는 `Query`를 둔다. ID 하나 또는 기존 타입으로 충분하면 그대로 사용한다.
- 단순 CRUD도 `UseCase`에서 저장소를 호출한다. 원자성이 필요한 작업은 같은 트랜잭션의 핸들을 공유하고 모두 성공한 뒤 커밋한다.

### `endpoint` — HTTP 요청과 응답
- `State(usecase): State<super::UseCase>`로 해당 기능을 받는다. 인증 정보와 권한을 확인하고 `ApiJson`, `ApiQuery`, `ApiPath` 등으로 검증한 입력을 실행 인자로 변환한다. 결과를 HTTP 응답으로 변환한다.
- 요청 타입과 HTTP 전용 응답 타입은 `endpoint`에 둔다. 예를 들어 `sample/feature/sample_create.rs`의 handler는 다음과 같다.

```rust
pub async fn handler(
    State(usecase): State<super::UseCase>,
    ApiJson(body): ApiJson<RequestBody>,
) -> ApiResult<ResponseData> {
    let sample = usecase.execute(super::Command { name: body.name }).await?;
    Ok(sample.into())
}
```

- `auth/jwt/api.rs`, `auth/jwt/web.rs`, `auth/session/api.rs`의 로그인 핸들러는 같은 로그인 `UseCase`로 사용자 ID를 얻는다. 이후 JWT 핸들러는 `JwtService`로 토큰을 발급하고 세션 핸들러는 `SessionLogin`으로 세션을 발급한다.
- `auth/session/api.rs`의 `me`처럼 추출한 값만 응답할 때는 별도 `UseCase`를 만들지 않는다.

### `usecase.rs`와 `Container` — 생성과 상태 추출
1. 도메인의 `<Domain>UseCases`에 기능별 필드를 추가한다. 예를 들어 `SampleUseCases::new`에서 `sample_create: feature::sample_create::UseCase::new(Arc::clone(db))`로 조립한다.
2. 같은 파일에서 HTTP handler가 추출할 타입에 `FromRef`를 구현한다. 요청 시 조립된 인스턴스를 복제한다.

```rust
impl axum::extract::FromRef<Arc<Container>> for feature::sample_create::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self {
        container.sample.sample_create.clone()
    }
}
```

3. 새 도메인이나 공유 의존성이 추가될 때 `app/container.rs`의 필드와 `Container::new`를 갱신한다. 기존 의존성으로 기능만 추가할 때는 도메인 조립 모듈에서 연결한다.
4. CLI는 필요한 의존성만 준비해 `UseCase::new(...).execute(...)`를 호출할 수 있다. `auth/feature/user_create_local.rs`와 `cli/mod.rs`처럼 진입점별 기본 역할과 계정 상태를 구분한다.

## 4. 저장소와 도메인 경계

### `app/db.rs` — 연결과 트랜잭션
- PostgreSQL 타입은 `crate::app::db`의 `Database`, `Conn`, `Tx<'a>`, `Handle<'a>`, `QueryBuilder` 별칭을 사용한다.
- `DatabaseExt`의 `with_conn_here`로 한 연결에서 작업한다. 여러 변경을 함께 커밋하거나 롤백해야 하면 `with_tx_here`를 사용한다. 두 메서드 모두 `async |handle|`에 `&mut Handle<'_>`을 전달한다. 이 핸들을 저장소에 그대로 넘긴다.
- `with_tx_here`는 콜백이 `Ok`를 반환하면 커밋한 뒤 결과를 돌려준다. `Err`이면 커밋하지 않고 원래 오류를 전파한다. 콜백 안의 조기 `Ok`도 커밋하므로, 커밋 없이 다음 항목으로 넘어가야 하는 파일 정리 루프처럼 직접 제어가 필요할 때는 `tx_here`와 `TxExt::commit_here`를 사용한다.
- 호출부에서 `crate::here!()`로 위치를 전달한다. 연결 획득, 트랜잭션 시작 및 커밋 오류는 확장 메서드에서 변환한다. 콜백에는 같은 핸들이 필요한 작업만 넣고, 기존 트랜잭션에 참여하는 함수에는 핸들을 전달한다.

### `repository` (`repository.rs` 또는 `repository/*.rs`)
- DB 접근 함수는 첫 인자로 `handle: &mut crate::app::db::Handle<'_>`를 받는다.
- 반환 타입은 `crate::Result<T>`를 사용하며, SQLx 오류는 `.map_err_internal("...", crate::here!())`로 변환한다.
- 자체 트랜잭션 시작·커밋, 인가 판단, 외부 API 호출을 하지 않는다.

### `entity.rs`
- DB 행 매핑(`#[derive(sqlx::FromRow)]`) 및 응답 직렬화(`serde::Serialize`) 타입을 둔다.
- 타임스탬프는 `#[sqlx(try_from = "jiff_sqlx::Timestamp")] pub created_at: jiff::Timestamp` 관례를 따른다.
- 상태 전이·불변식 검증은 엔터티 메서드에서 수행하고 위반 시 `crate::Error::new(Code::InvalidRequest, ...).at(crate::here!())`를 반환한다.

### 외부 시스템 연동
- 도메인에 이미 있는 연동 모듈과 포트를 먼저 확인한다. 구현을 교체할 필요가 있는 경계에만 추상화를 추가한다.

## 5. 오류와 테스트

- 오류는 `Error::new(Code::..., "메시지").at(crate::here!())` 또는 `ResultExt`로 변환한다.
- DB 통합 테스트는 `test_support::TestContext::run`의 격리된 스키마와 `context.container().await?`를 활용한다. HTTP 계약은 `app::http::router(container)`와 `tower::ServiceExt::oneshot`으로 검증한다.
- 테스트에서 조립 후 서비스 필드를 교체하면 기존 `UseCase`는 원래 핸들을 유지한다. 대역을 생성 시 주입하거나 영향을 받는 기능을 다시 조립한다. 예를 들어 Google 로그인 완료 테스트는 시작과 완료 두 기능을 함께 갱신한다.
