//! Routedroid privileged helper: owns the phone's TUN,
//! its /32 route, proxy ARP and the per-connection firewall, within the
//! bounds of the operator's policy file. Everything a session makes carries
//! its tag, and is undone when the controller stops, disconnects or dies.
//! `cleanup` runs after every instance (systemd `ExecStopPost`).

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use routedroid_helper_ipc::Activation;

use crate::admit::Gate;
use crate::env::{DEFAULT_STATE_DIR, Env};
use crate::fault::CrashHook;
use crate::kernel::System;

mod admit;
mod connection;
mod doctor;
mod env;
mod fault;
mod forwarding;
mod kernel;
mod leftover;
mod plan;
mod policy;
mod records;
mod serve;
mod session;
mod session_id;
mod survey;
#[cfg(test)]
mod test_util;

#[derive(Parser, Debug)]
#[command(version, about)]
struct Cli {
    /// One record per session: what its undo needs to know.
    #[arg(long, default_value = DEFAULT_STATE_DIR, global = true)]
    state_dir: PathBuf,
    /// Which interfaces and phone addresses the operator allows.
    #[arg(long, default_value = policy::DEFAULT_PATH, global = true)]
    policy: PathBuf,
    /// Test hook file: if its content equals a stage name, the helper SIGKILLs itself there.
    #[cfg(feature = "testing")]
    #[arg(long, default_value = fault::DEFAULT_CRASH_FILE, global = true)]
    crash_file: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Serve controllers (systemd socket or --socket), one session each.
    Serve {
        #[arg(long)]
        socket: Option<PathBuf>,
        /// Exit after the first session ends (systemd `Accept=yes` instances always do).
        #[arg(long)]
        once: bool,
        /// Only accept a controller with this uid.
        #[arg(long)]
        allow_uid: Option<u32>,
        /// Only accept root and this group's members, as the group database
        /// has them when the controller connects.
        #[arg(long)]
        allow_group: Option<String>,
    },
    /// Exit 1 while anything is left of a dead session.
    Check,
    /// Undo every dead session; exit 1 if anything remains.
    Cleanup,
    /// What Routedroid left behind and what gets in its way, with the
    /// changes `--repair` makes; exit 1 if anything is (still) wrong.
    Doctor {
        #[arg(long)]
        repair: bool,
    },
}

impl Cli {
    #[cfg(feature = "testing")]
    fn hook(&self) -> CrashHook {
        CrashHook(self.crash_file.clone())
    }

    #[cfg(not(feature = "testing"))]
    fn hook(&self) -> CrashHook {
        CrashHook
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .with_writer(std::io::stderr)
        // journald under systemd: no colour codes in the journal.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();
    let cli = Cli::parse();
    let hook = cli.hook();
    let env = || -> Result<Env<System>> {
        Ok(Env {
            kernel: System::new()?,
            state_dir: cli.state_dir.clone(),
            policy: cli.policy.clone(),
            hook,
        })
    };
    match &cli.cmd {
        Cmd::Serve {
            socket,
            once,
            allow_uid,
            allow_group,
        } => {
            // SAFETY: the runtime has not started yet, and nothing before
            // it spawns a thread.
            let activation = unsafe { Activation::take() }.context("socket activation")?;
            let options = serve::Options {
                socket: socket.clone(),
                gate: Gate {
                    uid: *allow_uid,
                    group: allow_group.clone(),
                },
                once: *once,
            };
            tokio::runtime::Runtime::new()?.block_on(serve::serve(env()?, options, activation))
        }
        Cmd::Check => doctor::check(&env()?),
        Cmd::Cleanup => doctor::cleanup(&env()?),
        Cmd::Doctor { repair } => doctor::run(&env()?, *repair),
    }
}
