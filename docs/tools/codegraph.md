# CodeGraph 사용 가이드

Rust 코드에서 정의를 찾거나 호출 관계와 변경 영향 범위를 좁힐 때 로컬 CodeGraph CLI를 활용한다. 아래 조회 예제는 저장소 루트에서 [CodeGraph v1.6.7](https://github.com/colbymchenry/codegraph/releases/tag/v1.6.7)로 확인했다. 처음 사용한다면 [설치 및 인덱스 초기화](../setups/codegraph.md)를 참고한다.

## 목적에 맞는 명령 선택

| 확인할 내용 | 명령 | 입력 |
|---|---|---|
| 기능 흐름과 관련 소스 | `explore` | 질문이나 관련 심볼 이름 |
| 정의 위치와 종류 | `query` | 이름과 선택적 종류 필터 |
| 심볼 본문 또는 파일 구조 | `node` | 심볼 이름 또는 파일 경로 |
| 호출자와 호출 대상 | `callers`, `callees` | 심볼 이름과 정의 파일 |
| 변경 영향 범위 | `impact` | 심볼 이름과 탐색 깊이 |
| 관련 테스트 후보 | `affected` | 변경할 소스 파일 경로 |

## 기능 흐름 탐색

시작점을 모르면 `explore`로 관련 소스와 호출 경로를 함께 살펴본다. 예를 들어 JWT 처리 흐름을 찾을 때는 다음과 같이 조회한다.

```sh
codegraph explore "TokenService jwt" --max-files 2
codegraph context TokenService --max-nodes 8 --no-code
```

`--max-files`는 소스 본문을 포함할 파일 수를 제한한다. 코드 없이 구조만 보려면 두 번째 명령처럼 `context`에 `--no-code`를 붙인다.

## 정의 찾기

타입이나 함수 이름을 알면 `query`로 후보를 찾는다. `espr::jwt::Config`처럼 Rust 경로를 알면 `mod`, `use`, 별칭, `pub use`를 따라 실제 정의 파일을 찾는다.

`Config`, `UseCase`, `handler`, `execute`처럼 여러 곳에서 쓰는 이름은 `--file`로 범위를 좁힌다. 메서드는 `UseCase::execute` 대신 인덱스에 기록된 이름 `execute`와 정의 파일을 전달한다.

```sh
codegraph query TokenService --kind struct --limit 5
codegraph node espr/src/jwt.rs --symbols-only
codegraph node Config --file espr/src/jwt.rs
codegraph node execute --file conbira/src/app/sample/feature/sample_create.rs
```

`--symbols-only`는 파일의 심볼 목록과 **이 파일을 사용하는 파일**을 보여준다. 기능명으로 경로부터 찾을 때는 `rg --files conbira/src | rg sample_create`처럼 검색한다. `conbira`에서는 다음 위치를 살펴본다.

| 확인 대상 | `conbira/src/app/` 기준 경로 | 주요 심볼 |
|---|---|---|
| 요청 처리와 기능 실행 | `<도메인>/feature/<action>.rs` | `endpoint::handler`, `UseCase::execute` |
| 유스케이스 생성과 Axum 상태 추출 | `<도메인>/usecase.rs` | `<Domain>UseCases::new`, `FromRef` |
| 상위 의존성 조립 | `container.rs` | `Container` |

## 호출 관계와 변경 영향 확인

`callers`로 호출자를, `callees`로 호출 대상을, `impact`로 변경의 영향을 받을 수 있는 코드를 찾는다.

```sh
codegraph callers execute --file conbira/src/app/sample/feature/sample_create.rs --limit 5
codegraph callees execute --file conbira/src/app/sample/feature/sample_create.rs --limit 5
codegraph impact execute --file conbira/src/app/sample/feature/sample_create.rs --depth 1
```

위 세 명령에서 `--file`은 정의 후보를 좁힌다. 경로나 경로 뒷부분이 일치하지 않으면 안내와 함께 모든 정의가 표시될 수 있다. 출력에 표시된 정의 경로를 먼저 확인한다. `--limit`는 정의별 결과 수를, `--depth 1`은 탐색 범위를 한 단계로 제한한다.

**정의가 맞아도 동명 메서드가 섞일 수 있다.** 위 예제의 `callers`와 `impact`에는 [핸들러의 `usecase.execute(...)`](../../conbira/src/app/sample/feature/sample_create.rs)와 [저장소의 SQLx `.execute(...)`](../../conbira/src/app/sample/repository.rs)가 함께 나타났다. 후자는 샘플 생성 유스케이스를 호출하지 않는다. 변경 범위를 정할 때는 호출부에서 메서드를 호출하는 객체의 타입과 `use` 선언을 확인한다.

## 테스트 후보 찾기

`affected`에 변경할 소스 파일 경로를 전달하면 의존 관계에서 찾은 테스트 파일을 보여준다.

```sh
codegraph affected espr/src/jwt.rs
```

이 명령은 테스트를 실행하지 않는다. 결과가 비어도 Rust 소스 내부의 `#[cfg(test)]` 모듈과 프로젝트의 필수 검증 범위를 따로 확인한다.

## 인덱스 관리

결과가 현재 코드와 다르면 `codegraph status`로 인덱스 상태를 확인한다. 변경분은 `codegraph sync .`으로 반영하고, 전체 재구축이 필요할 때만 `codegraph index .`를 사용한다.

명령별 옵션은 [공식 CLI 참조](https://github.com/colbymchenry/codegraph/blob/main/site/src/content/docs/reference/cli.md)에서 확인한다. 문서와 설치 버전이 다르면 `codegraph --version`으로 버전을 확인하고 `codegraph callers --help`처럼 로컬 도움말을 조회한다.
