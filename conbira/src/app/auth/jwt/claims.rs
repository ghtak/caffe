use serde_json::{Map, Value};

use crate::app::auth::AuthenticatedUser;

impl TryFrom<espr::jwt::Claims> for AuthenticatedUser {
    type Error = crate::Error;

    fn try_from(claims: espr::jwt::Claims) -> crate::Result<Self> {
        let user: Self = serde_json::from_value(Value::Object(claims.user)).map_err(|error| {
            crate::Error::new(crate::Code::Unauthorized, "Invalid user claims")
                .at(crate::here!())
                .cause(error)
        })?;
        if claims.sub != user.id.to_string() {
            return Err(
                crate::Error::new(crate::Code::Unauthorized, "Invalid user claims")
                    .at(crate::here!()),
            );
        }
        Ok(user)
    }
}

impl TryFrom<AuthenticatedUser> for Map<String, Value> {
    type Error = crate::Error;

    fn try_from(claims: AuthenticatedUser) -> crate::Result<Self> {
        use crate::error::ResultExt as _;

        let value = serde_json::to_value(claims)
            .map_err_internal("Failed to serialize user claims", crate::here!())?;

        match value {
            Value::Object(map) => Ok(map),
            _ => Err(crate::Error::internal("User claims must be an object").at(crate::here!())),
        }
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::*;
        use crate::app::auth::entity::UserStatus;

        #[test]
        fn claims_do_not_include_family_id() -> anyhow::Result<()> {
            let claims = AuthenticatedUser::new(42, UserStatus::Active, vec![]);
            let value = serde_json::to_value(claims)?;
            assert!(value.get("family_id").is_none());
            let decoded: AuthenticatedUser = serde_json::from_value(value)?;
            assert_eq!(decoded.id, 42);
            Ok(())
        }

        #[test]
        fn accepts_claims_without_family_id() {
            assert!(
                serde_json::from_value::<AuthenticatedUser>(
                    serde_json::json!({ "id": 42, "status": "active" })
                )
                .is_ok()
            );
        }

        #[test]
        fn claims_convert_to_json_map_and_deserialize_for_each_user_status() -> anyhow::Result<()> {
            for (status, name) in [
                (UserStatus::Registered, "registered"),
                (UserStatus::Active, "active"),
                (UserStatus::Inactive, "inactive"),
                (UserStatus::Withdrawn, "withdrawn"),
            ] {
                let map: Map<String, Value> =
                    AuthenticatedUser::new(42, status, vec!["rbac.read".into()]).try_into()?;
                // 토큰에 사용자 ID, 상태와 권한 코드가 포함된다.
                assert_eq!(
                    Value::Object(map.clone()),
                    serde_json::json!({"id": 42, "status": name, "permissions": ["rbac.read"]})
                );
                let decoded: AuthenticatedUser = serde_json::from_value(Value::Object(map))?;
                // 저장된 claim을 동일한 사용자 정보와 권한으로 읽는다.
                assert_eq!(decoded.id, 42);
                assert_eq!(decoded.status, status);
                assert_eq!(decoded.permissions, ["rbac.read"]);
            }
            Ok(())
        }

        #[test]
        fn older_claims_without_permissions_have_no_permissions() -> anyhow::Result<()> {
            let claims: AuthenticatedUser = serde_json::from_value(
                serde_json::json!({"id": 42, "family_id": "00000000-0000-0000-0000-000000000000", "status": "active"}),
            )?;
            assert!(claims.permissions.is_empty());
            let claims: AuthenticatedUser = serde_json::from_value(
                serde_json::json!({"id": 42, "family_id": "00000000-0000-0000-0000-000000000000", "status": "active", "permissions": ["rbac.read"]}),
            )?;
            assert!(claims.has_permission("rbac.read"));
            Ok(())
        }

        #[test]
        fn rejects_unknown_user_status_when_deserializing_claims() {
            // 정의되지 않은 상태는 유효한 사용자 claim으로 읽지 않는다.
            assert!(
                serde_json::from_value::<AuthenticatedUser>(
                    serde_json::json!({"id": 42, "family_id": "00000000-0000-0000-0000-000000000000", "status": "unknown"})
                )
                .is_err()
            );
        }
    }
}
