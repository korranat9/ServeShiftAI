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

pub struct Instance(Option<Box<Child>>);

impl Instance {
    pub fn pid(&self) -> Option<u32> {
        self.0.as_ref()?.id()
    }
    pub fn exited(&mut self) -> bool {
        self.0
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(Some(_))))
    }
    pub async fn stop(mut self, ms: u64, force: bool) -> Result<(), Self> {
        let Some(child) = self.0.as_mut() else {
            return Ok(());
        };
        if let Some(id) = child.id() {
            let _ = kill(Pid::from_raw(id as i32), Signal::SIGTERM);
            if matches!(
                timeout(Duration::from_millis(ms), child.wait()).await,
                Ok(Ok(_))
            ) {
                return Ok(());
            }
            if force && child.kill().await.is_ok() {
                return Ok(());
            }
            return Err(self);
        }
        Ok(())
    }
}

pub async fn launch(
    s: &Service,
    profile: Option<Profile>,
    client: &reqwest::Client,
    cancel: tokio::sync::oneshot::Receiver<()>,
    devices: Option<Vec<String>>,
    guard: Option<std::fs::File>,
) -> Result<Instance, &'static str> {
    let budget = Duration::from_millis(s.startup_ms);
    let mut instance = Instance(None);
    if s.backend == Backend::Process {
        let p = profile.ok_or("missing_profile")?;
        // Never adopt a listener left behind by another process.
        if p.port != 0 {
            drop(TcpListener::bind((Ipv4Addr::LOCALHOST, p.port)).map_err(|_| "port_in_use")?);
        }
        #[cfg(target_os = "linux")]
        let mut command = {
            // Keep the PID across exec. A signal is delivered if our launching
            // thread disappears, including a daemon killed without shutdown.
            let mut cmd = Command::new("/usr/bin/setpriv");
            cmd.args(["--pdeathsig", "TERM", "--"]).arg(p.executable);
            cmd
        };
        #[cfg(not(target_os = "linux"))]
        let mut command = Command::new(p.executable);
        command.args(p.args).env_clear();
        if let Some(dir) = p.work_dir {
            command.current_dir(&dir).env("HOME", &dir);
        }
        if let Some(ids) = devices {
            command.env("CUDA_VISIBLE_DEVICES", ids.join(","));
        }
        let child = command
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .stdin(Stdio::from(guard.ok_or("guard_failed")?))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "launch_failed")?;
        instance.0 = Some(Box::new(child));
    }
    let url = format!("http://127.0.0.1:{}{}", s.port, s.readiness);
    let probe = async {
        if s.backend == Backend::Mock {
            sleep(Duration::from_millis(80)).await;
            return Ok(());
        }
        if s.idle.is_some() {
            sleep(Duration::from_millis(200)).await;
            return if instance.exited() {
                Err("child_exited")
            } else {
                Ok(())
            };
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
        return Err(if instance.stop(s.stop_ms, true).await.is_ok() {
            kind
        } else {
            "stop_failed"
        });
    }
    Ok(instance)
}
