use super::entity::UserStatus;
use super::repository::user;
use crate::app::db::Handle;
use crate::app::rbac::repository::permission;

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct AuthenticatedUser {
    pub id: i64,
    pub status: UserStatus,
    #[serde(default)]
    pub permissions: Vec<String>,
}

impl AuthenticatedUser {
    pub fn new(id: i64, status: UserStatus, permissions: Vec<String>) -> Self {
        Self {
            id,
            status,
            permissions,
        }
    }

    pub fn has_permission(&self, code: &str) -> bool {
        self.permissions.iter().any(|permission| permission == code)
    }

    pub fn require_permission(&self, code: &str, at: &'static str) -> crate::Result<()> {
        if self.has_permission(code) {
            Ok(())
        } else {
            Err(crate::Error::new(crate::Code::Forbidden, "Permission denied").at(at))
        }
    }

    pub fn require_permissions(&self, codes: &[&str], at: &'static str) -> crate::Result<()> {
        if self.has_permissions(codes) {
            Ok(())
        } else {
            Err(crate::Error::new(crate::Code::Forbidden, "Permission denied").at(at))
        }
    }

    pub fn require_any_permission(&self, codes: &[&str], at: &'static str) -> crate::Result<()> {
        if self.has_any_permission(codes) {
            Ok(())
        } else {
            Err(crate::Error::new(crate::Code::Forbidden, "Permission denied").at(at))
        }
    }

    /// 빈 목록은 false를 반환한다.
    pub fn has_any_permission(&self, codes: &[&str]) -> bool {
        codes.iter().any(|code| self.has_permission(code))
    }

    /// 빈 목록은 true를 반환한다.
    pub fn has_permissions(&self, codes: &[&str]) -> bool {
        codes.iter().all(|code| self.has_permission(code))
    }

    pub(super) async fn load(handle: &mut Handle<'_>, id: i64) -> crate::Result<Option<Self>> {
        let Some(user) = user::find_by_id(handle, id).await? else {
            return Ok(None);
        };
        if !matches!(user.status, UserStatus::Registered | UserStatus::Active) {
            return Ok(None);
        }
        let permissions = permission::find_by_user_id(handle, id)
            .await?
            .into_iter()
            .map(|permission| permission.code)
            .collect();
        Ok(Some(Self::new(id, user.status, permissions)))
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::*;
        #[test]
        fn require_permission_returns_forbidden_with_caller_location() {
            let user = AuthenticatedUser::new(42, UserStatus::Active, vec!["rbac.read".into()]);
            // 보유한 권한은 통과하고, 없는 권한은 호출 위치를 보존해 거부한다.
            assert!(user.require_permission("rbac.read", "caller").is_ok());
            let error = user.require_permission("rbac.write", "caller").unwrap_err();
            assert_eq!(error.code, crate::Code::Forbidden);
            assert_eq!(error.at, Some("caller"));
        }
    }
}
