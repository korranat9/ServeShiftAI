mod api;
mod chat;
mod cli;
mod comfy;
mod custom;
mod login;
mod maintenance;
mod manage;
mod operations;
mod packages;
mod schema;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use registry::{
    Profiles, Store,
    jobs::{DEFAULT_MAX_JOBS_PER_SERVICE, Jobs, Retention},
    workflows::{Workflows, validate_all as validate_workflows},
};
use runtime::Scheduler;
use std::{net::Ipv4Addr, path::PathBuf, time::Duration};

#[derive(Parser)]
#[command(version, about = "Local AI service gateway and scheduler")]
struct Args {
    #[command(subcommand)]
    command: Option<cli::Action>,
    #[arg(long, default_value = "serveshiftai.sqlite")]
    db: PathBuf,
    #[arg(long,default_value_t=8484,value_parser=clap::value_parser!(u16).range(1024..))]
    port: u16,
    /// Browser-facing localhost port for passkeys over SSH tunnels.
    #[arg(long)]
    passkey_port: Option<u16>,
    /// Additional slot limit across all controllers.
    #[arg(long,default_value_t=2,value_parser=clap::value_parser!(u16).range(1..=128))]
    slots: u16,
    #[arg(long,default_value_t=64,value_parser=clap::value_parser!(u16).range(1..=1024))]
    queue_limit: u16,
    /// Let signed-in owners manage host commands for idle GPU workloads.
    #[arg(long)]
    allow_idle_commands: bool,
    /// Read trusted foreground launch profiles. Omit to disable launching executables.
    #[arg(long)]
    profiles: Option<PathBuf>,
    /// Trusted model and service installation manifest.
    #[arg(long)]
    packages: Option<PathBuf>,
    /// Read operator-reviewed ComfyUI workflow specs keyed by service ID.
    #[arg(long)]
    workflows: Option<PathBuf>,
    /// Maximum terminal renders retained per ComfyUI service.
    #[arg(long,default_value_t=DEFAULT_MAX_JOBS_PER_SERVICE as u32,value_parser=clap::value_parser!(u32).range(1..=10_000))]
    archive_max_jobs: u32,
    /// Maximum archived render media stored in SQLite, in MiB.
    #[arg(long,default_value_t=512,value_parser=clap::value_parser!(u64).range(1..=102_400))]
    archive_max_mib: u64,
    /// Seed a new registry with an explicitly synthetic chat service.
    #[arg(long)]
    demo: bool,
}
fn token(name: &str) -> Result<String> {
    let t = std::env::var(name).with_context(|| format!("set {name}"))?;
    ensure!(
        (24..=256).contains(&t.len()) && t.bytes().all(|c| c.is_ascii_graphic()),
        "{name} must contain 24 to 256 visible ASCII characters"
    );
    Ok(t)
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    if let Some(cmd) = args.command {
        return cli::run(cmd, args.port, token("SERVESHIFTAI_ADMIN_TOKEN")?).await;
    }
    let optional = |name: &str| std::env::var_os(name).map(|_| token(name)).transpose();
    let admin = optional("SERVESHIFTAI_ADMIN_TOKEN")?;
    let user = optional("SERVESHIFTAI_API_TOKEN")?;
    ensure!(admin.is_none() || admin != user, "use distinct tokens");
    let profiles = match &args.profiles {
        None => Profiles::new(),
        Some(path) => serde_json::from_slice(&std::fs::read(path)?).context("invalid profiles")?,
    };
    let workflows: Workflows = match &args.workflows {
        None => Workflows::new(),
        Some(path) => serde_json::from_slice(&std::fs::read(path)?).context("invalid workflows")?,
    };
    validate_workflows(&workflows)?;
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, args.port)).await?;
    let store = Store::open_with_setup(&args.db, admin.is_none())?;
    if args.demo && store.load()?.revision == 0 {
        let seed = serde_json::from_str(include_str!("../../../examples/demo.json"))?;
        store.save(&seed, &profiles, args.slots, args.port)?;
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .read_timeout(Duration::from_secs(300))
        .build()?;
    let scheduler = Scheduler::open(
        store,
        profiles,
        args.slots,
        args.port,
        args.queue_limit.into(),
        client.clone(),
    )?;
    let jobs = Jobs::open_with_retention(
        &args.db,
        Retention {
            max_jobs_per_service: args.archive_max_jobs as usize,
            max_bytes: args.archive_max_mib * 1024 * 1024,
        },
    )?;
    let accounts = registry::accounts::Accounts::open(&args.db)?;
    if admin.is_some() {
        accounts.seal()?;
    }
    let packages = match args.packages {
        Some(p) => serde_json::from_slice(&std::fs::read(p)?)?,
        None => Vec::new(),
    };
    packages::validate(&packages)?;
    if args.allow_idle_commands {
        scheduler.enable_commands();
    }
    scheduler.monitor();
    let router = api::routes(
        scheduler.clone(),
        client,
        (
            admin,
            user,
            accounts,
            args.passkey_port.unwrap_or(args.port),
        ),
        jobs,
        workflows,
        packages,
    );
    eprintln!("ServeShiftAI listening on http://127.0.0.1:{}", args.port);
    let closing = scheduler.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("SIGTERM");
            tokio::select! {_=tokio::signal::ctrl_c()=>{},_=term.recv()=>{}}
            closing.close();
        })
        .await?;
    scheduler.shutdown().await;
    Ok(())
}
