use std::sync::Arc;

use super::feature;
use crate::app::Container;
use crate::app::db::Database;

pub struct SampleUseCases {
    sample_create: feature::sample_create::UseCase,
    sample_read: feature::sample_read::UseCase,
    sample_search: feature::sample_search::UseCase,
    sample_update: feature::sample_update::UseCase,
}

impl SampleUseCases {
    pub(crate) fn new(db: &Arc<Database>) -> Self {
        Self {
            sample_create: feature::sample_create::UseCase::new(Arc::clone(db)),
            sample_read: feature::sample_read::UseCase::new(Arc::clone(db)),
            sample_search: feature::sample_search::UseCase::new(Arc::clone(db)),
            sample_update: feature::sample_update::UseCase::new(Arc::clone(db)),
        }
    }
}

impl axum::extract::FromRef<Arc<Container>> for feature::sample_create::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.sample.sample_create.clone() }
}

impl axum::extract::FromRef<Arc<Container>> for feature::sample_read::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.sample.sample_read.clone() }
}

impl axum::extract::FromRef<Arc<Container>> for feature::sample_search::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.sample.sample_search.clone() }
}

impl axum::extract::FromRef<Arc<Container>> for feature::sample_update::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.sample.sample_update.clone() }
}
