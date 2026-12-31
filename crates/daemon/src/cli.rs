//! Loopback administrator client. All mutations go through the running daemon.
use anyhow::{Result, ensure};
use clap::Subcommand;
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

#[derive(Subcommand)]
pub enum Action {
    /// Print live host metrics, resource reservations, queue and service state.
    Status,
    /// Start a service and retain it until stopped or returned to auto.
    Start { id: String },
    /// Disable new traffic and release after active requests finish.
    Stop { id: String },
    /// Enable on-demand startup and idle shutdown.
    Auto { id: String },
    /// Release an idle ready service without disabling it.
    Drain { id: String },
    /// Test a configured readiness URL without launching the service.
    Probe { id: String },
    /// Print an importable registry, including the current revision.
    Export,
    /// Replace the registry if the file revision is current.
    Apply { file: PathBuf },
    /// Convert OpenAPI JSON or YAML to reviewed route candidates.
    Openapi { file: PathBuf },
}

pub async fn run(command: Action, port: u16, admin: String) -> Result<()> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;
    let root = format!("http://127.0.0.1:{port}/admin");
    let action = |id: &str, verb: &str| -> Result<reqwest::RequestBuilder> {
        ensure!(
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "invalid service id"
        );
        Ok(client.post(format!("{root}/services/{id}/{verb}")))
    };
    let export = matches!(command, Action::Export);
    let request = match command {
        Action::Status | Action::Export => client.get(format!("{root}/status")),
        Action::Start { id } => action(&id, "start")?,
        Action::Stop { id } => action(&id, "stop")?,
        Action::Auto { id } => action(&id, "auto")?,
        Action::Drain { id } => action(&id, "drain")?,
        Action::Probe { id } => action(&id, "probe")?,
        Action::Apply { file } => client
            .put(format!("{root}/catalog"))
            .header("Content-Type", "application/json")
            .body(std::fs::read(file)?),
        Action::Openapi { file } => client
            .post(format!("{root}/openapi"))
            .body(std::fs::read_to_string(file)?),
    };
    let response = request.bearer_auth(admin).send().await?;
    let status = response.status();
    ensure!(status.is_success(), "admin request returned {status}");
    if status == reqwest::StatusCode::ACCEPTED {
        println!("Accepted. Use status to check completion.");
    } else {
        let value = response.json::<Value>().await?;
        println!(
            "{}",
            serde_json::to_string_pretty(if export { &value["catalog"] } else { &value })?
        );
    }
    Ok(())
}
