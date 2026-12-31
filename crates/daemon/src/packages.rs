//! Install only operator-defined data files. No commands or paths from the browser.
use crate::api::Problem;
use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use runtime::Scheduler;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::Command,
    sync::Arc,
};
use tempfile::NamedTempFile;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    service: registry::Service,
    files: Vec<Asset>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    source: String,
    target: PathBuf,
    sha256: String,
    bytes: u64,
}

pub fn validate(items: &[Package]) -> Result<()> {
    let mut ids = std::collections::HashSet::new();
    for p in items {
        ensure!(ids.insert(&p.service.id), "duplicate package");
        for file in &p.files {
            ensure!(
                file.target.is_absolute()
                    && file.bytes > 0
                    && file.bytes < i64::MAX as u64
                    && file.sha256.len() == 64
                    && file
                        .sha256
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    && (file.source.starts_with("https://")
                        || std::path::Path::new(&file.source).is_absolute()),
                "invalid package asset"
            );
        }
    }
    Ok(())
}

fn verify(mut reader: impl Read, a: &Asset) -> Result<()> {
    let mut hash = Sha256::new();
    let n = std::io::copy(&mut reader, &mut hash)?;
    ensure!(
        n == a.bytes && format!("{:x}", hash.finalize()) == a.sha256,
        "checksum mismatch"
    );
    Ok(())
}
fn install_file(a: &Asset) -> Result<()> {
    ensure!(
        a.target.is_absolute() && a.bytes > 0 && a.bytes < i64::MAX as u64,
        "invalid asset"
    );
    if a.target.try_exists()? {
        ensure!(
            a.target.is_file() && !a.target.is_symlink(),
            "invalid target"
        );
        return verify(std::fs::File::open(&a.target)?, a);
    }
    let dir = a
        .target
        .parent()
        .ok_or_else(|| anyhow::anyhow!("no parent"))?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    if a.source.starts_with("https://") {
        let status = Command::new("/usr/bin/curl")
            .env_clear()
            .args([
                "-q",
                "--fail",
                "--silent",
                "--globoff",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-time",
                "1800",
                "--max-filesize",
                &a.bytes.to_string(),
                "--output",
            ])
            .arg(tmp.path())
            .arg(&a.source)
            .status()?;
        ensure!(status.success(), "download failed")
    } else {
        ensure!(
            std::path::Path::new(&a.source).is_absolute(),
            "expected absolute source"
        );
        std::io::copy(
            &mut std::fs::File::open(&a.source)?.take(a.bytes + 1),
            &mut tmp,
        )?;
    }
    tmp.flush()?;
    verify(tmp.reopen()?, a)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(&a.target)?;
    Ok(())
}
#[derive(Clone)]
struct Library {
    items: Arc<Vec<Package>>,
    scheduler: Scheduler,
    lock: Arc<tokio::sync::Mutex<()>>,
}
async fn list(State(lib): State<Library>) -> Json<Value> {
    let catalog = lib.scheduler.snapshot().catalog;
    let items: Vec<_> = lib
        .items
        .iter()
        .map(|p| {
            let bytes = p.files.iter().fold(0u64, |n, f| n.saturating_add(f.bytes));
            let registered = catalog.services.iter().any(|s| s.id == p.service.id);
            json!({"service":p.service,"bytes":bytes,"registered":registered})
        })
        .collect();
    Json(json!(items))
}
async fn install(
    State(lib): State<Library>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let guard = lib
        .lock
        .try_lock_owned()
        .map_err(|_| runtime::Failure::Conflict)?;
    let p = lib
        .items
        .iter()
        .find(|p| p.service.id == id)
        .ok_or(runtime::Failure::Unknown)?;
    let mut catalog = lib.scheduler.snapshot().catalog;
    if catalog.services.iter().any(|s| s.id == id) {
        return Err(runtime::Failure::Conflict.into());
    }
    catalog.services.push(p.service.clone());
    lib.scheduler.validate_install(&catalog)?;
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        let p = lib.items.iter().find(|p| p.service.id == id).unwrap();
        for file in &p.files {
            install_file(file).map_err(|_| Problem(StatusCode::BAD_GATEWAY, "asset_failed"))?;
        }
        Ok(Json(json!({"revision":lib.scheduler.update(catalog)?})))
    })
    .await
    .map_err(|_| runtime::Failure::Storage)?
}
pub fn routes(items: Vec<Package>, scheduler: Scheduler) -> Router<crate::api::App> {
    Router::new()
        .route("/admin/packages", get(list))
        .route("/admin/packages/{id}", post(install))
        .with_state(Library {
            items: Arc::new(items),
            scheduler,
            lock: Default::default(),
        })
}
