use espr::tracing::FilterHandle;

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Console,
    File,
}

pub struct Command {
    pub target: Target,
    pub filter: String,
}

#[derive(Clone)]
pub struct UseCase {
    filters: FilterHandle,
}

impl UseCase {
    pub fn new(filters: FilterHandle) -> Self { Self { filters } }

    pub fn execute(&self, command: Command) -> crate::Result<()> {
        let result = match command.target {
            Target::Console => self.filters.set_console(&command.filter),
            Target::File => self.filters.set_file(&command.filter),
        };
        match result {
            Ok(()) => Ok(()),
            Err(espr::Error::InvalidParameter(message)) => {
                Err(crate::Error::new(crate::Code::InvalidRequest, message).at(crate::here!()))
            }
            Err(espr::Error::InvalidState(message)) => Err(crate::Error::new(
                crate::Code::InvalidConfiguration,
                message,
            )
            .at(crate::here!())),
            Err(error) => Err(crate::Error::internal("Failed to change log filter")
                .at(crate::here!())
                .cause(error)),
        }
    }
}

pub mod endpoint {
    use axum::extract::State;

    use super::{Command, Target};
    use crate::app::auth::AuthenticatedUser;
    use crate::app::http::extract::{ApiJson, ApiPath};
    use crate::app::http::response::{ApiResponse, ApiResult};

    #[derive(Debug, serde::Deserialize, espr_derive::Validate)]
    pub struct RequestBody {
        pub filter: String,
    }

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiPath(target): ApiPath<Target>,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<()> {
        caller.require_permission("tracing.filter.manage", crate::here!())?;
        usecase.execute(Command {
            target,
            filter: request.filter,
        })?;
        Ok(ApiResponse::empty())
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::{Command, Target, UseCase};

        #[test]
        fn updates_console_filter_and_rejects_invalid_filter() {
            const CHILD: &str = "CAFFE_FILTER_UPDATE_TEST_CHILD";
            if std::env::var_os(CHILD).is_some() {
                let guard = espr::tracing::initialize(&espr::tracing::Config {
                    console: Some(espr::tracing::Console {
                        filter: Some("off".into()),
                        buffered_lines_limit: 128,
                        lossy: false,
                        ansi: false,
                    }),
                    ..Default::default()
                })
                .unwrap();
                let usecase = UseCase::new(guard.filters());
                let command = |filter: &str| Command {
                    target: Target::Console,
                    filter: filter.into(),
                };
                tracing::debug!(target: "filter_update_probe", "hidden before update");
                usecase
                    .execute(command("filter_update_probe=debug"))
                    .unwrap();
                // 유효한 변경은 로그를 활성화하고 잘못된 변경은 기존 필터를
                // 유지한다.
                tracing::debug!(target: "filter_update_probe", "visible after update");
                let error = usecase
                    .execute(command("filter_update_probe=invalid"))
                    .unwrap_err();
                assert_eq!(error.code, crate::Code::InvalidRequest);
                tracing::debug!(target: "filter_update_probe", "visible after invalid update");
                return;
            }

            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "app::tracing::feature::filter_update::tests::contract::updates_console_filter_and_rejects_invalid_filter"])
                .env(CHILD, "1")
                .env_remove("RUST_LOG")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let logs = String::from_utf8_lossy(&output.stderr);
            assert!(!logs.contains("hidden before update"));
            assert!(logs.contains("visible after update"));
            assert!(logs.contains("visible after invalid update"));
        }

        #[test]
        fn disabled_outputs_return_configuration_error() {
            let usecase = UseCase::new(espr::tracing::FilterHandle::disabled());
            for target in [Target::Console, Target::File] {
                let error = usecase
                    .execute(Command {
                        target,
                        filter: "info".into(),
                    })
                    .unwrap_err();
                // 설정되지 않은 출력은 구성 오류를 반환한다.
                assert_eq!(error.code, crate::Code::InvalidConfiguration);
            }
        }
    }
}
