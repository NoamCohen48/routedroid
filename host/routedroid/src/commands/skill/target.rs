//! Where each agent keeps its skills.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use super::{Agent, Where};

pub struct Target {
    pub agent: Option<Agent>,
    /// The skill's own file.
    pub path: PathBuf,
}

/// The directories that decide where to write.
pub struct Roots {
    /// `$HOME`, or the project's directory.
    pub base: PathBuf,
    /// Claude Code's configuration: `.claude`, or `$CLAUDE_CONFIG_DIR`.
    pub claude: PathBuf,
}

pub fn targets(at: &Where, installing: bool) -> Result<Vec<Target>> {
    if let Some(dir) = &at.dir {
        return Ok(vec![Target {
            agent: None,
            path: file(dir),
        }]);
    }
    let roots = if at.project {
        Roots {
            base: ".".into(),
            claude: "./.claude".into(),
        }
    } else {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            bail!("HOME is not set: name a directory with --dir");
        };
        let claude = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|dir| !dir.is_empty())
            .map_or_else(|| home.join(".claude"), PathBuf::from);
        Roots { base: home, claude }
    };
    Ok(chosen(&roots, &at.agent, installing))
}

/// The agents asked for; else, installing, those found here (all if none
/// is); uninstalling, all.
pub fn chosen(roots: &Roots, asked: &[Agent], installing: bool) -> Vec<Target> {
    let all = [Agent::Claude, Agent::Agents];
    let mut agents: Vec<Agent> = all.into_iter().filter(|a| asked.contains(a)).collect();
    if agents.is_empty() && installing {
        agents = all.into_iter().filter(|a| found(roots, *a)).collect();
    }
    if agents.is_empty() {
        agents = all.to_vec();
    }
    agents
        .into_iter()
        .map(|agent| {
            let skills = match agent {
                Agent::Claude => roots.claude.join("skills"),
                Agent::Agents => roots.base.join(".agents").join("skills"),
            };
            Target {
                agent: Some(agent),
                path: file(&skills),
            }
        })
        .collect()
}

fn found(roots: &Roots, agent: Agent) -> bool {
    match agent {
        Agent::Claude => roots.claude.is_dir(),
        Agent::Agents => [".agents", ".codex", ".config/opencode"]
            .iter()
            .any(|dir| roots.base.join(dir).is_dir()),
    }
}

fn file(skills: &Path) -> PathBuf {
    skills.join("routedroid").join("SKILL.md")
}
