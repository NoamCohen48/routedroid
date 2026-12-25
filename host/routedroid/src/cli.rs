//! Command-line surface. Each subcommand lives in `commands/`.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::commands::connect::ConnectArgs;
use crate::commands::notifications;
use crate::commands::phones::RememberArgs;
use crate::commands::setup::SetupArgs;
use crate::commands::skill::SkillCommand;
use crate::commands::start::StartArgs;
use crate::commands::stop::StopArgs;

#[derive(Debug, Parser)]
#[command(
    name = "routedroid",
    version,
    about = "Make an Android phone a reachable host on your LAN over ADB (client of routedroidd)",
    after_help = crate::exit::help()
)]
pub struct Cli {
    /// Control socket of routedroidd.
    #[arg(long, global = true, env = routedroid_ipc::socket::SOCKET_ENV, default_value_os_t = routedroid_ipc::socket::default_path())]
    pub socket: PathBuf,
    /// Print JSON instead of text: one document per answer, one line per event.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// List attached devices and whether Routedroid can use them.
    Devices,
    /// List the host's network interfaces and whether a phone may join through each.
    Interfaces,
    /// Connect a phone; stays attached until it ends or Ctrl-C, unless --detach.
    Start(StartArgs),
    /// Connect phones and return once they are on the LAN (for scripts and
    /// agents). A phone already connected counts as success.
    Connect(ConnectArgs),
    /// Disconnect phones and wait until they are gone.
    #[command(visible_alias = "disconnect")]
    Stop(StopArgs),
    /// List the remembered phones.
    Phones,
    /// Remember a phone: a name for it, the options it connects with, and
    /// to connect it whenever it is plugged in.
    Remember(RememberArgs),
    /// Forget a remembered phone.
    Forget {
        /// A serial or remembered name.
        phone: String,
    },
    /// Show live device connections.
    Status {
        /// Only this phone (a serial or remembered name); none if it is not connected.
        phone: Option<String>,
    },
    /// Follow what the daemon reports (connections, phones), until Ctrl-C.
    Events,
    /// Show whether the daemon shows desktop notifications, or turn them
    /// on or off (kept across restarts).
    Notifications {
        #[arg(value_enum)]
        set: Option<notifications::Switch>,
    },
    /// Check adb, the helper, its policy and what Routedroid left behind;
    /// exit 1 if anything fails.
    Doctor {
        /// Make the changes the checks name (by default only lists them).
        #[arg(long)]
        repair: bool,
    },
    /// Print the CLI and daemon versions.
    Version,
    /// First-time setup, with sudo: the user's group, the interface phones
    /// join through (in the helper's policy) and the user's daemon.
    Setup(SetupArgs),
    /// Install the skill that teaches coding agents to use routedroid.
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
    },
    /// Print a shell completion script, e.g. `routedroid completions bash >
    /// ~/.local/share/bash-completion/completions/routedroid`.
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
    /// Write the man pages into DIR (for packaging).
    #[command(hide = true)]
    Manpages { dir: PathBuf },
}
