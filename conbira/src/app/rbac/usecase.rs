use std::sync::Arc;

use super::feature;
use crate::app::Container;
use crate::app::db::Database;

pub struct RbacUseCases {
    permission_create: feature::permission_create::UseCase,
    permission_delete: feature::permission_delete::UseCase,
    permission_list: feature::permission_list::UseCase,
    role_create: feature::role_create::UseCase,
    role_delete: feature::role_delete::UseCase,
    role_detail: feature::role_detail::UseCase,
    role_list: feature::role_list::UseCase,
    role_permission_add: feature::role_permission_add::UseCase,
    role_permission_list: feature::role_permission_list::UseCase,
    role_permission_remove: feature::role_permission_remove::UseCase,
    role_user_list: feature::role_user_list::UseCase,
    role_user_search: feature::role_user_search::UseCase,
    user_role_add: feature::user_role_add::UseCase,
    user_role_list: feature::user_role_list::UseCase,
    user_role_remove: feature::user_role_remove::UseCase,
}
impl RbacUseCases {
    pub(crate) fn new(db: &Arc<Database>) -> Self {
        Self {
            permission_create: feature::permission_create::UseCase::new(Arc::clone(db)),
            permission_delete: feature::permission_delete::UseCase::new(Arc::clone(db)),
            permission_list: feature::permission_list::UseCase::new(Arc::clone(db)),
            role_create: feature::role_create::UseCase::new(Arc::clone(db)),
            role_delete: feature::role_delete::UseCase::new(Arc::clone(db)),
            role_detail: feature::role_detail::UseCase::new(Arc::clone(db)),
            role_list: feature::role_list::UseCase::new(Arc::clone(db)),
            role_permission_add: feature::role_permission_add::UseCase::new(Arc::clone(db)),
            role_permission_list: feature::role_permission_list::UseCase::new(Arc::clone(db)),
            role_permission_remove: feature::role_permission_remove::UseCase::new(Arc::clone(db)),
            role_user_list: feature::role_user_list::UseCase::new(Arc::clone(db)),
            role_user_search: feature::role_user_search::UseCase::new(Arc::clone(db)),
            user_role_add: feature::user_role_add::UseCase::new(Arc::clone(db)),
            user_role_list: feature::user_role_list::UseCase::new(Arc::clone(db)),
            user_role_remove: feature::user_role_remove::UseCase::new(Arc::clone(db)),
        }
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::permission_create::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.permission_create.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::permission_delete::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.permission_delete.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::permission_list::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.permission_list.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_create::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.role_create.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_delete::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.role_delete.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_detail::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.role_detail.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_list::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.role_list.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_permission_add::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.role_permission_add.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_permission_list::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.role_permission_list.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_permission_remove::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self {
        container.rbac.role_permission_remove.clone()
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_user_list::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.role_user_list.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::role_user_search::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.role_user_search.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::user_role_add::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.user_role_add.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::user_role_list::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.user_role_list.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::user_role_remove::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.rbac.user_role_remove.clone() }
}
