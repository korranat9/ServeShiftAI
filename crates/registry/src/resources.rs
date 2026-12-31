//! Logical resource limits. These values are supplied by the operator.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    #[serde(default)]
    pub live: bool,
    pub cpu_threads: u16,
    pub ram_mib: u32,
    /// Usable MiB per logical device, after reserving headroom.
    pub gpus: BTreeMap<String, u32>,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            live: false,
            cpu_threads: 12,
            ram_mib: 49152,
            gpus: BTreeMap::from([("gpu-a".into(), 14336), ("gpu-b".into(), 14336)]),
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub cpu_threads: u16,
    pub ram_mib: u32,
    pub gpu_count: u8,
    pub vram_mib: u32,
    pub gpu_ids: Vec<String>,
    pub exclusive: bool,
}
impl Budget {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.cpu_threads > 0 && self.ram_mib > 0 && self.gpus.len() <= 32,
            "invalid resource budget"
        );
        for (id, mb) in &self.gpus {
            ensure!(
                *mb > 0 && super::token(id) && !id.contains(['/', ':', '.']),
                "invalid logical GPU"
            );
        }
        Ok(())
    }
    pub fn check(&self, r: &Request) -> Result<()> {
        ensure!(
            r.cpu_threads <= self.cpu_threads && r.ram_mib <= self.ram_mib,
            "request exceeds host budget"
        );
        let ids: BTreeSet<_> = r.gpu_ids.iter().collect();
        ensure!(
            ids.len() == r.gpu_ids.len() && ids.iter().all(|id| self.gpus.contains_key(*id)),
            "unknown or duplicate GPU"
        );
        if r.gpu_count == 0 {
            ensure!(
                r.vram_mib == 0 && ids.is_empty() && !r.exclusive,
                "CPU service cannot reserve VRAM"
            );
        } else {
            ensure!(
                r.vram_mib > 0
                    && self
                        .gpus
                        .iter()
                        .filter(
                            |(id, mb)| (ids.is_empty() || ids.contains(*id)) && **mb >= r.vram_mib
                        )
                        .count()
                        >= usize::from(r.gpu_count),
                "not enough compatible GPUs"
            );
        }
        Ok(())
    }
}
