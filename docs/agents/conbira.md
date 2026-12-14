# Conbira 백엔드 설계

`conbira/src/app/`은 인증·게시판·파일 등 도메인별로 기능을 묶는다. 아래 경로는 구현을 추적하기 위한 예시다. 변경에 적용할 필수 규칙은 [프로젝트별 규칙](../../AGENTS.md#8-프로젝트별-규칙)에서 확인한다.

## 기능의 진입점과 책임

샘플 생성 요청을 따라가면 HTTP 처리, 실행 정책, 저장소의 경계를 확인할 수 있다.

| 경로 | 역할 |
|---|---|
| [앱 라우터](../../conbira/src/app/http.rs) → [도메인 라우터](../../conbira/src/app/sample/mod.rs) | 공개 경로를 도메인 기능에 연결한다. |
| [생성 기능](../../conbira/src/app/sample/feature/sample_create.rs) | `endpoint`가 요청 본문을 실행 입력으로 바꾸고 결과를 HTTP 응답으로 변환한다. `UseCase`는 요청마다 달라지는 입력과 생성 시 받은 의존성을 사용해 저장소를 호출한다. |
| [저장소](../../conbira/src/app/sample/repository.rs) → [엔터티](../../conbira/src/app/sample/entity.rs) | 호출자가 선택한 연결에서 쿼리를 실행하고 조회 결과를 도메인 타입에 매핑한다. |

[컨테이너](../../conbira/src/app/container.rs)는 도메인에서 공유할 의존성을 준비한다. [도메인 조립 코드](../../conbira/src/app/sample/usecase.rs)는 기능별 인스턴스를 만들고 `FromRef`를 통해 Axum 핸들러에 필요한 값만 전달한다. 기존 의존성으로 기능을 추가하는 경우와 여러 도메인이 함께 쓰는 의존성을 추가하는 경우의 변경 범위가 다르다.

## 같은 기능을 여러 경로에서 쓰는 경우

- [CLI의 계정 생성](../../conbira/src/cli/mod.rs)은 필요한 의존성을 직접 구성해 [계정 생성 기능](../../conbira/src/app/auth/feature/user_create_local.rs)을 호출한다. 기본 역할과 초기 상태는 진입점에 따라 다를 수 있다.
- [JWT 로그인](../../conbira/src/app/auth/jwt/api.rs)과 [세션 로그인](../../conbira/src/app/auth/session/api.rs)은 사용자 신원 확인을 공유하고 인증 수단을 발급하는 단계에서 갈라진다. 세션의 `me`는 추출된 사용자 정보를 그대로 응답하므로 별도의 실행 객체를 만들지 않는다.

## 연결과 트랜잭션

[DB 확장 메서드](../../conbira/src/app/db.rs)는 콜백에 같은 타입의 가변 핸들을 전달한다. 저장소 함수는 연결과 트랜잭션 중 무엇을 사용할지 결정할 필요가 없다.

| 호출 방식 | 종료 시 동작 |
|---|---|
| `with_conn_here` | 한 연결을 사용하는 콜백의 결과를 반환한다. |
| `with_tx_here` | 콜백이 조기에 반환하더라도 `Ok`이면 커밋을 시도한다. `Err`이면 커밋하지 않고 오류를 전파한다. |
| `tx_here`와 `commit_here` | 호출자가 커밋 시점을 결정한다. [파일 정리 루프](../../conbira/src/app/file_asset/service.rs)는 대상이 없거나 외부 삭제가 실패하면 커밋을 건너뛴다. |

## 테스트 격리

[테스트 지원 코드](../../conbira/src/test_support.rs)의 `TestContext::run`은 DB 스키마를 격리한다. `context.container().await?`로 만든 컨테이너를 앱 라우터에 연결해 HTTP 계약을 검증할 수 있다.

컨테이너의 필드를 바꿔도 기능 생성 시 복제한 핸들은 바뀌지 않는다. [Google 로그인 테스트](../../conbira/src/app/auth/feature/user_login_google_complete.rs)는 대역을 연결한 뒤 로그인 시작과 완료 기능을 모두 다시 조립한다.
