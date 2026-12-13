use conbira::app::db::{Database, DatabaseExt as _};
use conbira::error::ResultExt as _;

#[derive(serde::Deserialize)]
struct Bootstrap {
    database: espr::sqlxdb::Config,
    kms: conbira::key_management::Config,
}

pub async fn run(
    options: &conbira::option::Options,
    command: &crate::option::DekCommand,
) -> conbira::Result<()> {
    use crate::option::DekCommand;
    let path = options
        .env_file
        .as_deref()
        .unwrap_or_else(|| std::path::Path::new(".env"));
    match dotenvy::from_path(path) {
        Ok(_) => (),
        Err(dotenvy::Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => {
            return Err(conbira::Error::internal("Failed to load environment file")
                .at(conbira::here!())
                .cause(e));
        }
    }
    let bootstrap: Bootstrap = espr::config::load(&options.config, Some("CONBIRA"))
        .map_err_internal(
            "Failed to load database and KMS configuration",
            conbira::here!(),
        )?;
    let deks = bootstrap.kms.create_service()?;
    let db = Database::new(&bootstrap.database)
        .await
        .map_err_internal("Failed to initialize database", conbira::here!())?;
    db.with_conn_here(conbira::here!(), async |handle| {
        match command {
            DekCommand::Generate { id, description } => {
                deks.create(handle, id, description.as_deref()).await?;
                println!("Created DEK: {id}");
            }
        }
        Ok(())
    })
    .await
}
