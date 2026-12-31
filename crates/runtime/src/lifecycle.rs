//! Operators may grant permission to own a foreground child. HTTP-only
//! registrations are never signalled.
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use registry::{Backend, Profile, Service};
use std::{
    net::{Ipv4Addr, TcpListener},
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    time::{sleep, timeout},
};

pub struct Instance(Option<Child>);

impl Instance {
    pub fn exited(&mut self) -> bool {
        self.0
            .as_mut()
            .is_some_and(|c| !matches!(c.try_wait(), Ok(None)))
    }
    pub async fn stop(mut self, ms: u64) -> bool {
        let Some(mut child) = self.0.take() else {
            return true;
        };
        if let Some(id) = child.id() {
            let _ = kill(Pid::from_raw(id as i32), Signal::SIGTERM);
            if matches!(
                timeout(Duration::from_millis(ms), child.wait()).await,
                Ok(Ok(_))
            ) {
                return true;
            }
            return child.kill().await.is_ok();
        }
        true
    }
}

pub async fn launch(
    s: &Service,
    profile: Option<Profile>,
    client: &reqwest::Client,
    cancel: tokio::sync::oneshot::Receiver<()>,
    devices: Option<Vec<String>>,
) -> Result<Instance, &'static str> {
    let budget = Duration::from_millis(s.startup_ms);
    let mut instance = Instance(None);
    if s.backend == Backend::Process {
        let p = profile.ok_or("missing_profile")?;
        // Never adopt a listener left behind by another process.
        drop(TcpListener::bind((Ipv4Addr::LOCALHOST, p.port)).map_err(|_| "port_in_use")?);
        let mut command = Command::new(p.executable);
        command.args(p.args).env_clear();
        if let Some(ids) = devices {
            command.env("CUDA_VISIBLE_DEVICES", ids.join(","));
        }
        let child = command
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "launch_failed")?;
        instance.0 = Some(child);
    }
    let url = format!("http://127.0.0.1:{}{}", s.port, s.readiness);
    let probe = async {
        if s.backend == Backend::Mock {
            sleep(Duration::from_millis(80)).await;
            return Ok(());
        }
        loop {
            if instance.exited() {
                return Err("child_exited");
            }
            if client
                .get(&url)
                .timeout(Duration::from_millis(500))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                return Ok(());
            }
            sleep(Duration::from_millis(60)).await;
        }
    };
    let outcome = tokio::select! {
        biased;
        _=cancel=>Err("cancelled"),
        res=timeout(budget,probe)=>res.unwrap_or(Err("startup_timeout")),
    };
    if let Err(kind) = outcome {
        return Err(if instance.stop(s.stop_ms).await {
            kind
        } else {
            "stop_failed"
        });
    }
    Ok(instance)
}
