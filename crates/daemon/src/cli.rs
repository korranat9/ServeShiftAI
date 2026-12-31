//! Loopback administrator client. All mutations go through the running daemon.
use anyhow::{Result, ensure};
use clap::Subcommand;
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

#[derive(Subcommand)]
pub enum Action {
    /// Print live host metrics, resource reservations, queue and service state.
    Status,
    /// Print a compact live snapshot every second until interrupted.
    Watch {
        /// Exit after this many samples. Omit for continuous output.
        #[arg(long, value_parser=clap::value_parser!(u32).range(1..))]
        count: Option<u32>,
    },
    /// Start a service and retain it until stopped or returned to auto.
    Start { id: String },
    /// Disable new traffic and release after active requests finish.
    #[command(visible_alias = "pause")]
    Stop { id: String },
    /// Enable on-demand startup and idle shutdown.
    #[command(visible_alias = "resume")]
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
        Action::Watch { count } => {
            let mut remaining = count;
            loop {
                let value = client
                    .get(format!("{root}/status"))
                    .bearer_auth(&admin)
                    .send()
                    .await?
                    .error_for_status()?
                    .json::<Value>()
                    .await?;
                print_sample(&value);
                if let Some(n) = &mut remaining {
                    *n -= 1;
                    if *n == 0 {
                        return Ok(());
                    }
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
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

fn print_sample(snapshot: &Value) {
    let host = &snapshot["host"];
    let mode = if snapshot["free"]["live"] == true {
        "live"
    } else {
        "simulation"
    };
    println!(
        "{} | slots {}/{} | waiting {}",
        mode,
        snapshot["reserved"],
        snapshot["capacity"],
        snapshot["queue"].as_array().map_or(0, Vec::len)
    );
    if host.is_null() {
        println!("Awaiting host telemetry");
    } else {
        println!(
            "  CPU {:.1}% of {} threads | RAM {} / {} MiB available",
            host["cpu_percent"].as_f64().unwrap_or_default(),
            host["threads"],
            host["ram_available_mib"],
            host["ram_total_mib"]
        );
        for g in host["gpus"].as_array().into_iter().flatten() {
            println!(
                "  {} {} | load {}% | VRAM {} / {} MiB free | {} C | {} W | fan {}%",
                g["name"],
                g["id"],
                g["utilization"],
                g["free_mib"],
                g["total_mib"],
                g["temperature"],
                g["watts"],
                g["fan"]
            );
        }
    }
    for s in snapshot["services"].as_array().into_iter().flatten() {
        println!(
            "  {} {} | active {} | devices {} | blocked by {}",
            s["id"], s["state"], s["active"], s["devices"], s["blocked_by"]
        );
    }
}
