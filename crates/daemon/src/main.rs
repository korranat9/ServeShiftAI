mod api;
mod chat;
mod cli;
mod comfy;
mod custom;
mod schema;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use registry::{Profiles, Store};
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
    /// Additional slot limit across all controllers.
    #[arg(long,default_value_t=2,value_parser=clap::value_parser!(u16).range(1..=128))]
    slots: u16,
    #[arg(long,default_value_t=64,value_parser=clap::value_parser!(u16).range(1..=1024))]
    queue_limit: u16,
    /// Read trusted foreground launch profiles. Omit to disable launching executables.
    #[arg(long)]
    profiles: Option<PathBuf>,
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
    let admin = token("SERVESHIFTAI_ADMIN_TOKEN")?;
    if let Some(cmd) = args.command {
        return cli::run(cmd, args.port, admin).await;
    }
    let user = token("SERVESHIFTAI_API_TOKEN")?;
    ensure!(admin != user, "use distinct tokens");
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, args.port)).await?;
    let profiles = match &args.profiles {
        None => Profiles::new(),
        Some(path) => serde_json::from_slice(&std::fs::read(path)?).context("invalid profiles")?,
    };
    let store = Store::open(&args.db)?;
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
    scheduler.monitor();
    let router = api::routes(
        scheduler.clone(),
        client,
        admin,
        user,
        registry::jobs::Jobs::open(&args.db)?,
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
