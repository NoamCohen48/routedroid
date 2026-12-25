//! For the session's life the host's side of it stays in place: whenever the
//! kernel reports a change, whatever that took away is put back (see
//! [`repair`]). A session whose foundation is gone for good ends, with the
//! reason, rather than staying up without passing a packet.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::{Instant, sleep};
use tracing::{debug, warn};

use super::keeper::Kept;
use crate::env::Env;
use crate::forwarding::Baseline;
use crate::kernel::{Monitor, System};
use crate::plan::Plan;
use crate::session::{Health, repair};

/// Changes come in bursts; look once they have settled.
const SETTLE: Duration = Duration::from_millis(100);
/// How often to look again while something is wrong, change or no change.
const RECHECK: Duration = Duration::from_secs(2);
/// How long the host may be without its old address before it has moved: a
/// DHCP client may drop and re-add it.
const MOVE_GRACE: Duration = Duration::from_secs(10);

pub struct Watcher {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Watcher {
    /// Looks once at once: something may have changed since the plan.
    pub fn spawn(
        env: Arc<Env<System>>,
        plan: Plan,
        lan_forwarding: Baseline,
        lost: mpsc::Sender<Kept>,
    ) -> Self {
        let (stop, mut stopped) = oneshot::channel();
        let task = tokio::spawn(async move {
            if let Err(why) = watch(env, plan, lan_forwarding, &mut stopped).await {
                let _ = lost.send(Kept::Lost(why)).await;
            }
        });
        Self { stop, task }
    }

    /// Returns once no repair is running or can start: one that overlapped
    /// the undo would put back what was just removed.
    pub async fn stop(self) {
        drop(self.stop);
        if let Err(e) = self.task.await {
            warn!(error = %e, "watcher panicked");
        }
    }
}

/// `Err` is why the session cannot go on; `Ok` that it was told to stop.
async fn watch(
    env: Arc<Env<System>>,
    plan: Plan,
    lan_forwarding: Baseline,
    stopped: &mut oneshot::Receiver<()>,
) -> Result<(), String> {
    let monitor = Monitor::open().map_err(|e| format!("watch the network: {e}"))?;
    let mut guard = None;
    let mut moved_since = None;
    let mut last_error = String::new();
    loop {
        let (env, plan, was) = (Arc::clone(&env), plan.clone(), lan_forwarding.clone());
        // Never dropped half-way: it runs to its end even when stopping.
        let (health, now) = spawn_blocking(move || {
            let health = repair(&env.kernel, &plan, &was, &mut guard);
            (health, guard)
        })
        .await
        .map_err(|e| format!("repair: {e}"))?;
        guard = now;
        match &health {
            Ok(Health::Moved(why)) => {
                let since = *moved_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= MOVE_GRACE {
                    return Err(why.clone());
                }
            }
            Ok(Health::Good | Health::Waiting) => moved_since = None,
            Err(_) => {}
        }
        let error = health
            .as_ref()
            .map_or_else(|e| format!("{e:#}"), |_| String::new());
        if error != last_error {
            if !error.is_empty() {
                warn!(%error, "cannot repair the session yet");
            }
            last_error = error;
        }
        let healthy = matches!(health, Ok(Health::Good));
        tokio::select! {
            _ = &mut *stopped => return Ok(()),
            changed = monitor.changed() => {
                changed.map_err(|e| format!("watch the network: {e}"))?;
                debug!("the network changed");
                tokio::select! {
                    _ = &mut *stopped => return Ok(()),
                    () = sleep(SETTLE) => {}
                }
            }
            () = sleep(RECHECK), if !healthy => {}
        }
    }
}
