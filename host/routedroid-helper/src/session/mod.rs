//! One applied session as an RAII guard. It starts and ends under the
//! [`Records`] lock: recorded first, then applied; undone, then forgotten.
//! Teardown has one path, [`undo`], which `stop`, a failed `start`, `Drop`
//! and the sweep after a crash all use.

use std::sync::Arc;

use anyhow::{Result, bail};
use tracing::{error, info, warn};

use crate::env::Env;
use crate::forwarding::Baseline;
use crate::kernel::Kernel;
use crate::leftover;
use crate::plan::Plan;
use crate::records::{Record, Records};

mod apply;
mod repair;
mod undo;

pub use repair::{Health, repair};
pub use undo::undo;

pub struct Session<K: Kernel> {
    env: Arc<Env<K>>,
    plan: Plan,
    record: Record,
    tun: Option<K::Tun>,
    over: bool,
}

impl<K: Kernel> Session<K> {
    /// Sweep what dead sessions left, then apply the plan. On failure
    /// everything applied so far is undone before returning; if that fails
    /// too, the record stays for the next sweep.
    pub fn start(env: Arc<Env<K>>, mut plan: Plan) -> Result<Self> {
        let records = Records::lock(&env.state_dir)?;
        leftover::sweep(&env, &records)?;
        let others = records.readable()?;
        plan.settle_tun(&env.kernel, &others)?;
        let request = plan.request();
        let (tun, phone_ip, lan_if) = (&request.tun, request.phone_ip, &request.lan_if);
        if let Some(other) = others
            .iter()
            .find(|r| r.tun == *tun || r.phone_ip == phone_ip)
        {
            bail!("{tun} or {phone_ip} is held by session {}", other.session);
        }
        let record = Record {
            session: plan.session(),
            tun: tun.clone(),
            phone_ip,
            lan_if: lan_if.clone(),
            lan_forwarding: Baseline::read(&env.kernel, &others, lan_if)?,
            lease: request.lease.clone(),
        };
        records.write(&record)?;
        env.hook.at("recorded");
        let mut session = Self {
            env,
            plan,
            record,
            tun: None,
            over: false,
        };
        match session.apply() {
            Ok(()) => Ok(session),
            Err(error) => Err(match session.end(&records) {
                Ok(()) => error,
                Err(undo) => error.context(format!("rollback failed too: {undo:#}")),
            }),
        }
    }

    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// What the LAN's forwarding was before Routedroid.
    pub fn lan_forwarding(&self) -> &Baseline {
        &self.record.lan_forwarding
    }

    pub fn tun(&self) -> Option<&K::Tun> {
        self.tun.as_ref()
    }

    pub fn stop(mut self) -> Result<()> {
        self.teardown()
    }

    fn teardown(&mut self) -> Result<()> {
        let records = Records::lock(&self.env.state_dir)?;
        self.end(&records)
    }

    fn end(&mut self, records: &Records) -> Result<()> {
        self.over = true;
        // Closing the TUN first takes the phone's route with it.
        drop(self.tun.take());
        self.env.hook.at("undone:tun");
        // Someone deleted the TUN and a sweep took the session for dead: it
        // is undone, and its address may be another's by now.
        if !records.contains(self.record.session) {
            info!(session = %self.record.session, "already undone");
            return Ok(());
        }
        undo(&self.env, records, &self.record)
    }
}

#[cfg(test)]
impl<K: Kernel> Session<K> {
    /// What SIGKILL does: the TUN goes with its fd, nothing is undone.
    pub fn crash(mut self) {
        self.over = true;
    }
}

impl<K: Kernel> Drop for Session<K> {
    fn drop(&mut self) {
        if !self.over {
            warn!(session = %self.record.session, "session dropped without stop; undoing");
            if let Err(e) = self.teardown() {
                error!(error = %format!("{e:#}"), "undo failed; left for the next sweep");
            }
        }
    }
}

#[cfg(test)]
mod tests;
