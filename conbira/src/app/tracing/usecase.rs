use std::sync::Arc;

use crate::app::Container;

impl axum::extract::FromRef<Arc<Container>> for super::feature::filter_update::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { Self::new(container.tracing_filters.clone()) }
}
