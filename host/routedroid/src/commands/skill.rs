//! `routedroid skill`: the instructions that teach coding agents this CLI,
//! carried in the binary (so they match it) and written where agents look.
//! None of it needs the daemon.

mod target;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;

use crate::exit;
use crate::output::print_json;
use target::Target;

const SKILL: &str = include_str!("../../skill/SKILL.md");
/// A file with this in it is ours to replace and remove.
const MARKER: &str = "<!-- installed by `routedroid skill install`";

#[derive(Debug, Subcommand)]
pub enum SkillCommand {
    /// Write the skill where coding agents look for it; again after an
    /// upgrade to refresh it.
    Install(Where),
    /// Remove the installed skill.
    Uninstall(Where),
    /// Print the skill, for an agent this command does not know.
    Show,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    /// Claude Code (~/.claude/skills).
    Claude,
    /// Codex, opencode and others that read ~/.agents/skills.
    Agents,
}

#[derive(Debug, Args)]
pub struct Where {
    /// Which agents (repeatable); by default the ones found here, else all.
    #[arg(long, value_enum)]
    pub agent: Vec<Agent>,
    /// This project (.claude/skills, .agents/skills) instead of your home.
    #[arg(long)]
    pub project: bool,
    /// A skills directory of your choosing.
    #[arg(long, value_name = "DIR", conflicts_with_all = ["agent", "project"])]
    pub dir: Option<PathBuf>,
    /// Replace or remove a file that is not Routedroid's.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Installed,
    Updated,
    Unchanged,
    Removed,
    NotInstalled,
    /// Someone else's file: left alone without `--force`.
    Refused,
}

#[derive(Debug, Serialize)]
struct Done {
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<Agent>,
    path: PathBuf,
    action: Action,
}

pub fn run(command: &SkillCommand, json: bool) -> Result<i32> {
    let (at, apply): (_, fn(&Path, bool) -> Result<Action>) = match command {
        SkillCommand::Show => {
            print!("{SKILL}");
            return Ok(exit::OK);
        }
        SkillCommand::Install(at) => (at, install),
        SkillCommand::Uninstall(at) => (at, uninstall),
    };
    let targets = target::targets(at, matches!(command, SkillCommand::Install(_)))?;
    let mut done = Vec::new();
    for Target { agent, path } in targets {
        let action = apply(&path, at.force)?;
        done.push(Done {
            agent,
            path,
            action,
        });
    }
    if json {
        print_json(&done)?;
    } else {
        done.iter().for_each(print);
    }
    let refused = done.iter().any(|d| d.action == Action::Refused);
    Ok(if refused { exit::PROBLEMS } else { exit::OK })
}

fn print(done: &Done) {
    let path = done.path.display();
    match done.action {
        Action::Installed => println!("installed {path}"),
        Action::Updated => println!("updated {path}"),
        Action::Unchanged => println!("up to date: {path}"),
        Action::Removed => println!("removed {path}"),
        Action::NotInstalled => println!("not installed: {path}"),
        Action::Refused => {
            eprintln!("error: {path} is not Routedroid's: left alone (--force overrides)");
        }
    }
}

/// What is at `path`: nothing, our skill, or something else. A link is
/// something else, wherever it points.
fn existing(path: &Path) -> Result<Option<(bool, Vec<u8>)>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context(format!("read {}", path.display())),
    };
    if meta.is_symlink() {
        return Ok(Some((false, Vec::new())));
    }
    let text = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let ours = String::from_utf8_lossy(&text).contains(MARKER);
    Ok(Some((ours, text)))
}

fn install(path: &Path, force: bool) -> Result<Action> {
    let action = match existing(path)? {
        None => Action::Installed,
        Some((true, text)) if text == SKILL.as_bytes() => return Ok(Action::Unchanged),
        Some((ours, _)) if ours || force => Action::Updated,
        Some(_) => return Ok(Action::Refused),
    };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        if path.is_symlink() {
            std::fs::remove_file(path)?;
        }
        std::fs::write(path, SKILL)
    };
    write().with_context(|| format!("write {}", path.display()))?;
    Ok(action)
}

fn uninstall(path: &Path, force: bool) -> Result<Action> {
    match existing(path)? {
        None => return Ok(Action::NotInstalled),
        Some((false, _)) if !force => return Ok(Action::Refused),
        Some(_) => {}
    }
    std::fs::remove_file(path).with_context(|| format!("remove {}", path.display()))?;
    // Its directory too, unless something else was put there.
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir(dir);
    }
    Ok(Action::Removed)
}

#[cfg(test)]
mod tests;
