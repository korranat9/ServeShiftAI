//! Read-only host samples. No inference traffic or process arguments.
use serde::Serialize;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::System;

#[derive(Clone, Debug, Serialize)]
pub struct Gpu {
    pub id: String,
    pub name: String,
    pub total_mib: u32,
    pub free_mib: u32,
    pub utilization: Option<u8>,
    pub temperature: Option<i16>,
    pub watts: Option<f32>,
    pub fan: Option<u8>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Host {
    pub sampled_ms: u64,
    pub cpu_percent: f32,
    pub threads: usize,
    pub ram_total_mib: u64,
    pub ram_available_mib: u64,
    pub gpus: Option<Vec<Gpu>>,
    #[serde(skip)]
    pub(crate) created: Instant,
}
impl Host {
    pub fn fresh(&self) -> bool {
        self.created.elapsed() < Duration::from_secs(6)
    }
}

fn parse(text: &str) -> Option<Vec<Gpu>> {
    let mut cards = Vec::new();
    for line in text.lines() {
        let parts: Vec<_> = line.split(',').map(str::trim).collect();
        let [id, name, total, free, load, temp, watts, fan] = parts.as_slice() else {
            return None;
        };
        if !id.starts_with("GPU-") || cards.iter().any(|g: &Gpu| g.id == *id) {
            return None;
        }
        let total_mib = total.parse().ok()?;
        let free_mib = free.parse().ok()?;
        if total_mib == 0 || free_mib > total_mib {
            return None;
        }
        cards.push(Gpu {
            id: id.to_string(),
            name: name.to_string(),
            total_mib,
            free_mib,
            utilization: load.parse().ok(),
            temperature: temp.parse().ok(),
            watts: watts.parse::<f32>().ok().filter(|v| v.is_finite()),
            fan: fan.parse().ok(),
        });
    }
    Some(cards)
}
async fn gpus() -> Option<Vec<Gpu>> {
    let mut cmd = tokio::process::Command::new("/usr/bin/nvidia-smi");
    cmd.args(["--query-gpu=uuid,name,memory.total,memory.free,utilization.gpu,temperature.gpu,power.draw,fan.speed","--format=csv,noheader,nounits"])
        .env_clear().kill_on_drop(true);
    let res = tokio::time::timeout(Duration::from_secs(2), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !res.status.success() {
        return None;
    }
    parse(std::str::from_utf8(&res.stdout).ok()?)
}
pub(crate) async fn run(scheduler: super::Scheduler) {
    let mut sys = System::new();
    sys.refresh_cpu_all();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if scheduler.inner.lock().expect("scheduler").closing {
            return;
        }
        let created = Instant::now();
        let cards = gpus().await;
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let sample = Host {
            created,
            sampled_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            cpu_percent: sys.global_cpu_usage(),
            threads: sys.cpus().len(),
            ram_total_mib: sys.total_memory() >> 20,
            ram_available_mib: sys.available_memory() >> 20,
            gpus: cards,
        };
        scheduler.inner.lock().expect("scheduler").host = Some(sample);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_metrics_and_invalid_identity() {
        let line = "GPU-123, Example, 16384, 15360, 1, 42, 6.4, N/A";
        let gpu = parse(line).unwrap().pop().unwrap();
        assert_eq!(gpu.fan, None);
        assert_eq!(gpu.free_mib, 15360);
        assert!(parse(&format!("{line}\n{line}")).is_none());
        assert!(parse("missing").is_none());
    }
}
