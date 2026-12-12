use std::sync::Arc;

use super::feature;
use crate::app::Container;
use crate::app::db::Database;
use crate::app::file_asset::service::FileAssetService;

pub struct BoardUseCases {
    comment_create: feature::comment_create::UseCase,
    comment_delete: feature::comment_delete::UseCase,
    comment_list: feature::comment_list::UseCase,
    comment_update: feature::comment_update::UseCase,
    post_attachment_download: feature::post_attachment_download::UseCase,
    post_create: feature::post_create::UseCase,
    post_read: feature::post_read::UseCase,
    post_search: feature::post_search::UseCase,
    post_update: feature::post_update::UseCase,
    post_upload: feature::post_upload::UseCase,
}
impl BoardUseCases {
    pub(crate) fn new(db: &Arc<Database>, service: &Arc<FileAssetService>) -> Self {
        Self {
            comment_create: feature::comment_create::UseCase::new(Arc::clone(db)),
            comment_delete: feature::comment_delete::UseCase::new(Arc::clone(db)),
            comment_list: feature::comment_list::UseCase::new(Arc::clone(db)),
            comment_update: feature::comment_update::UseCase::new(Arc::clone(db)),
            post_attachment_download: feature::post_attachment_download::UseCase::new(
                Arc::clone(db),
                Arc::clone(service),
            ),
            post_create: feature::post_create::UseCase::new(Arc::clone(db), Arc::clone(service)),
            post_read: feature::post_read::UseCase::new(Arc::clone(db)),
            post_search: feature::post_search::UseCase::new(Arc::clone(db)),
            post_update: feature::post_update::UseCase::new(Arc::clone(db), Arc::clone(service)),
            post_upload: feature::post_upload::UseCase::new(Arc::clone(db), Arc::clone(service)),
        }
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::comment_create::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.comment_create.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::comment_delete::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.comment_delete.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::comment_list::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.comment_list.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::comment_update::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.comment_update.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::post_attachment_download::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self {
        container.board.post_attachment_download.clone()
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::post_create::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.post_create.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::post_read::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.post_read.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::post_search::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.post_search.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::post_update::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.post_update.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::post_upload::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.board.post_upload.clone() }
}
