use std::sync::Arc;

use super::feature;
use crate::app::Container;
use crate::app::db::Database;
use crate::app::file_asset::service::FileAssetService;

pub struct FileAssetUseCases {
    file_asset_attach: feature::file_asset_attach::UseCase,
    file_asset_cleanup: feature::file_asset_cleanup::UseCase,
    file_asset_delete: feature::file_asset_delete::UseCase,
    file_asset_download: feature::file_asset_download::UseCase,
    file_asset_list: feature::file_asset_list::UseCase,
    file_asset_upload: feature::file_asset_upload::UseCase,
}
impl FileAssetUseCases {
    pub(crate) fn new(db: &Arc<Database>, service: &Arc<FileAssetService>) -> Self {
        Self {
            file_asset_attach: feature::file_asset_attach::UseCase::new(
                Arc::clone(db),
                Arc::clone(service),
            ),
            file_asset_cleanup: feature::file_asset_cleanup::UseCase::new(
                Arc::clone(db),
                Arc::clone(service),
            ),
            file_asset_delete: feature::file_asset_delete::UseCase::new(
                Arc::clone(db),
                Arc::clone(service),
            ),
            file_asset_download: feature::file_asset_download::UseCase::new(
                Arc::clone(db),
                Arc::clone(service),
            ),
            file_asset_list: feature::file_asset_list::UseCase::new(Arc::clone(db)),
            file_asset_upload: feature::file_asset_upload::UseCase::new(
                Arc::clone(db),
                Arc::clone(service),
            ),
        }
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::file_asset_attach::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self {
        container.file_asset.file_asset_attach.clone()
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::file_asset_cleanup::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self {
        container.file_asset.file_asset_cleanup.clone()
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::file_asset_delete::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self {
        container.file_asset.file_asset_delete.clone()
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::file_asset_download::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self {
        container.file_asset.file_asset_download.clone()
    }
}
impl axum::extract::FromRef<Arc<Container>> for feature::file_asset_list::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.file_asset.file_asset_list.clone() }
}
impl axum::extract::FromRef<Arc<Container>> for feature::file_asset_upload::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self {
        container.file_asset.file_asset_upload.clone()
    }
}
