<div align="center">

# ☕ caffe

**Rust 서버 개발을 위한 공통 기반과 애플리케이션 워크스페이스**

설정부터 인증, 데이터 접근, 관리 CLI까지.<br>
공통 라이브러리 **espr**와 이를 사용하는 애플리케이션 **conbira**를 함께 개발합니다.

![Rust](https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white)
![React](https://img.shields.io/badge/React-20232A?style=flat-square&logo=react&logoColor=61DAFB)
![TypeScript](https://img.shields.io/badge/TypeScript-3178C6?style=flat-square&logo=typescript&logoColor=white)
![PostgreSQL](https://img.shields.io/badge/PostgreSQL-4169E1?style=flat-square&logo=postgresql&logoColor=white)

[프로젝트 구성](#프로젝트-구성) · [빠른 시작](#빠른-시작) · [설정 관리](#설정-관리) · [개발](#개발)

</div>

---

- **공통 서버 기반** — 설정, HTTP·TLS, DB 연결, 인증, 로깅을 제공하는 Rust 라이브러리
- **앱과 관리 도구** — 서버와 관리 CLI를 함께 구성한 Conbira
- **사용자 관리** — 로컬 사용자 생성, 목록·상세 조회, 계정 상태 변경
- **역할 기반 접근 제어(RBAC)** — 역할·권한 관리와 사용자별 역할 할당
- **인증 연계** — 로컬·Google OIDC 로그인, JWT와 캐시 기반 세션 인증
- **기본 게시판** — 게시글 작성·조회·수정·검색, 댓글 관리와 첨부파일
- **파일 관리** — S3 호환 스토리지 기반 업로드·다운로드, 파일 목록 조회·삭제
- **배포 설정** — TOML과 환경변수로 구성하고, 운영 비밀값은 배포 환경의 Secret으로 주입
- **웹 프런트엔드** — React·TypeScript 기반 Conbira UI
- **AI 개발 워크플로우** — 요구사항 정리부터 설계·구현·테스트·코드 리뷰·커밋까지 지원하는 [에이전트 스킬](.agents/skills/) 포함

## 프로젝트 구성

| 프로젝트 | 역할 |
| --- | --- |
| [**espr**](espr/) | 서버 애플리케이션을 위한 공통 기능 라이브러리 |
| [**espr-derive**](espr-derive/) | `espr`과 함께 사용하는 derive 매크로 |
| [**espr-cli**](espr-cli/) | HTTP·HTTPS 서버와 공통 기능 사용 예제 |
| [**conbira**](conbira/) | `espr`을 활용한 샘플 서버와 관리 CLI |
| [**conbira-ui**](conbira-ui/) | React·TypeScript 웹 프런트엔드 |

## 빠른 시작

Rust, [just](https://github.com/casey/just), Docker Compose를 준비합니다. 모든 명령은 워크스페이스 루트에서 실행합니다. `just`가 각 프로젝트의 작업 디렉터리로 이동합니다.

### 1. 개발 서비스 실행

```sh
docker compose -f tests/docker/docker-compose.yml up -d --wait postgres valkey rustfs
```

로컬 PostgreSQL·Valkey·S3 호환 스토리지를 실행합니다. 새 PostgreSQL 볼륨에는 앱과 테스트용 DB를 자동 생성합니다.

### 2. 키와 환경변수 준비

```sh
just conbira-cli-generate-ed25519
```

출력된 키 값을 `conbira/.env`에 넣고 DB·캐시·S3 연결값을 설정합니다. 생성 명령은 파일을 자동 수정하지 않습니다.

```dotenv
CONBIRA_DATABASE__URL=postgres://postgres:postgres@localhost:5432/conbira
CONBIRA_CACHE__URL=redis://localhost:6379
CONBIRA_AUTH__JWT__ED25519__PRIVATE_KEY=<Base64 PEM>
CONBIRA_AUTH__JWT__ED25519__PUBLIC_KEY=<Base64 PEM>
CONBIRA_FILE_ASSET__S3__ACCESS_KEY_ID=rustfsadmin
CONBIRA_FILE_ASSET__S3__SECRET_ACCESS_KEY=rustfspasswd
CONBIRA_FILE_ASSET__S3__ENDPOINT=http://localhost:19000
```

[config.toml](conbira/config.toml)의 앱 설정을 확인합니다. 파일 업로드를 사용하려면 설정의 S3 버킷을 스토리지에 준비합니다.

### 3. DB 마이그레이션과 서버 실행

```sh
just conbira-cli-migration
just conbira-app
```

기본 HTTP 주소는 `http://127.0.0.1:18080`입니다. 웹 UI 개발 서버는 별도 터미널에서 실행합니다.

```sh
just conbira-ui-install
just conbira-ui-dev
```

## 설정 관리

### 설정의 위치

| 위치 | 용도 |
| --- | --- |
| [conbira/config.toml](conbira/config.toml) | 서버와 관리 CLI의 기본 설정 파일 |
| `conbira/.env` | 로컬 개발용 환경변수 |
| 실행 환경 | 운영 Secret에서 주입하는 비밀값과 배포별 환경변수 |

설정 우선순위는 실행 환경, `.env`, TOML 순입니다. `CONBIRA_` 접두어와 `__`로 TOML 항목을 재정의합니다. 파일 경로는 `--config`, 환경변수 파일은 `--env-file`로 지정할 수 있습니다.

운영에서는 DB·캐시 접속 정보, KMS 키 목록, S3 자격 증명, JWT와 TLS의 개인 키, Google OIDC 클라이언트 시크릿을 배포 환경의 Secret에 등록하고 `CONBIRA_*` 환경변수로 주입합니다. 예를 들어 `auth.google_oidc.client_secret`은 `CONBIRA_AUTH__GOOGLE_OIDC__CLIENT_SECRET`에 매핑합니다. JWT 키 쌍과 TLS 인증서·개인 키의 환경변수에는 Base64로 인코딩한 PEM을 사용합니다.

### 기존 DB 설정에서 전환

1. 업그레이드 전에 현재 배포의 설정 원본과 Secret을 확인합니다. DB에만 있는 설정값은 기존 버전의 CLI로 확인해 이전할 값을 확보합니다.
2. `trace`, `database`, `cache`, `http`, `auth`, `file_asset`과 사용 중인 `tls` 설정을 새 `config.toml`에 맞춰 구성합니다. 비밀값은 배포 환경의 Secret에 등록합니다. 기존 JWT 서명 키는 같은 값을 주입합니다. KMS를 사용하는 배포에서는 기존 KEK 목록과 기본 KEK ID를 유지합니다.
3. 설정과 Secret을 연결해 새 버전을 배포하고 서버를 재시작합니다. 기동, 로그인, 파일 업로드와 다운로드를 확인합니다. 이후 설정 변경도 서버 재시작 시 반영됩니다.

새 버전은 TOML과 환경변수에서 설정을 읽습니다. 이전 설정이 담긴 테이블과 행은 DB에 보존됩니다.

### KMS 키 관리

`just conbira-cli-kek-generate <id>`는 초기 KEK 목록과 기본 KEK ID를 출력합니다. 로컬 `.env` 또는 운영 Secret에 각각 `CONBIRA_KMS__KEYS`와 `CONBIRA_KMS__PRIMARY_KEK_ID`로 등록합니다. `just conbira-cli-kek-add <id>`는 기존 목록과 기본 KEK ID를 읽고 새 키를 포함한 목록을 출력합니다. `just conbira-cli-dek-generate <id>`는 `config.toml`의 `[kms]` 설정을 사용해 현재 기본 KEK로 보호한 DEK를 DB에 저장합니다.

### 인증 설정과 모듈

[인증 모듈](conbira/src/app/auth/mod.rs)에서 각 설정과 같은 이름의 하위 모듈을 연결합니다.

| 설정 | 구현 위치 | 용도 |
| --- | --- | --- |
| `auth.password_hash` | [password_hash.rs](conbira/src/app/auth/password_hash.rs) | 로컬 계정의 비밀번호 해싱과 검증. Argon2 설정은 `auth.password_hash.argon2`에 둡니다. |
| `auth.google_oidc` | [google_oidc.rs](conbira/src/app/auth/google_oidc.rs) | Google 로그인 연동 |
| `auth.jwt` | [jwt/](conbira/src/app/auth/jwt/) | JWT 발급과 갱신. `auth.jwt.ed25519`와 `auth.jwt.refresh_token`이 필요합니다. |
| `auth.session` | [session/](conbira/src/app/auth/session/) | 캐시 기반 세션 발급과 `Session-Id` 헤더 인증 |

`auth.jwt`와 `auth.session` 중 하나 이상을 설정합니다. JWT 전용이면 `auth.session`을 생략합니다. 세션 전용이면 `auth.jwt` 하위 섹션과 `CONBIRA_AUTH__JWT__`로 시작하는 환경변수를 모두 생략합니다.

## 개발

### 코드 검사

Rust 포맷 검사에는 nightly 도구 체인을 사용합니다. 프런트엔드 개발에는 Node.js와 npm이 필요합니다.

```sh
rustup toolchain install nightly  # 포맷 검사에 사용
just                             # 명령 목록
just fmt                         # Rust 서식 정리
just check                       # Rust 포맷 및 Clippy 검사
```

### 테스트

테스트용 PostgreSQL과 Valkey는 [Compose 설정](tests/docker/docker-compose.yml)으로 실행합니다.

```sh
docker compose -f tests/docker/docker-compose.yml up -d --wait postgres valkey
```

새 PostgreSQL 볼륨에는 `conbira`, `conbira_dev`, `conbira_test`, `espr_test` DB를 자동 생성합니다. 기존 볼륨에는 초기화 SQL을 다시 실행하지 않으므로, 누락된 DB를 직접 생성해야 합니다.

테스트 기본 접속 호스트는 `192.168.1.20`입니다. 로컬 Compose를 사용할 때는 환경변수로 주소를 지정합니다. espr와 conbira의 DB를 분리하려면 다음과 같이 실행합니다.

```sh
CAFFE_DATABASE_URL=postgres://postgres:postgres@localhost:5432/espr_test \
CAFFE_CACHE_URL=redis://localhost:6379 \
cargo test -p espr --locked

CAFFE_DATABASE_URL=postgres://postgres:postgres@localhost:5432/conbira_test \
CAFFE_CACHE_URL=redis://localhost:6379 \
cargo test -p conbira --locked
```

기본 환경에서는 `just test`로 워크스페이스 전체를 검사합니다. `CAFFE_DATABASE_URL`을 지정하면 두 크레이트 모두 같은 DB 주소를 사용합니다. 테스트 접속값인 `CAFFE_*`와 앱 실행·관리 CLI의 `CONBIRA_*`는 별도로 설정합니다.

```sh
just test               # ignored 제외
just test-show-console  # 테스트 출력 표시
just test-ignored       # ignored만 실행
just test-all           # ignored 포함
```

마이그레이션을 별도로 검증하려면 빈 DB를 준비하고 `conbira/.env`의 `CONBIRA_DATABASE__URL`을 해당 DB 주소로 설정한 뒤 `just conbira-cli-migration`을 실행합니다.

### 프런트엔드

프런트엔드 개발과 검증은 다음 명령을 사용합니다. UI 테스트와 브라우저 검증 방법은 [Conbira UI README](conbira-ui/README.md)를 참고합니다.

```sh
just conbira-ui-install
just conbira-ui-dev
just conbira-ui-check
just conbira-ui-lint
just conbira-ui-build
```

<details>
<summary>Oracle 테스트 실행</summary>

Oracle 테스트는 ignored로 분리되어 있습니다. 필요하면 Compose 파일의 Oracle 예시 블록을 `services` 아래로 옮기고 주석을 해제한 뒤 실행합니다.

```sh
docker compose -f tests/docker/docker-compose.yml up -d --wait oracle
just test-ignored
```

기본 Oracle 접속값은 `192.168.1.20:31521/FREEPDB1`, 사용자·비밀번호는 `oracle`입니다. 다른 환경에서는 `CAFFE_ORACLE_CONNECT_STRING`, `CAFFE_ORACLE_USERNAME`, `CAFFE_ORACLE_PASSWORD`로 지정합니다.

</details>
