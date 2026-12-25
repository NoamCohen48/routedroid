//! `check`, `cleanup` and `doctor`: what dead sessions left behind (see
//! [`leftover`]), and what on the host gets in Routedroid's way. Only
//! objects proven Routedroid's are ever touched.

use anyhow::{Result, ensure};
use routedroid_helper_ipc::Finding;

use crate::env::Env;
use crate::kernel::Kernel;
use crate::leftover::{self, Leftover};
use crate::records::Records;

/// Fails while anything is left of a dead session; changes nothing.
pub fn check<K: Kernel>(env: &Env<K>) -> Result<()> {
    fail_on(&leftovers(env)?)
}

/// Remove all of it (systemd's `ExecStopPost`, and uninstalling).
pub fn cleanup<K: Kernel>(env: &Env<K>) -> Result<()> {
    let (_, remaining) = leftover::sweep(env, &Records::lock(&env.state_dir)?)?;
    fail_on(&remaining)
}

fn fail_on(findings: &[Finding]) -> Result<()> {
    let all: Vec<_> = findings
        .iter()
        .map(|f| format!("{}: {}", f.subject, f.problem))
        .collect();
    ensure!(all.is_empty(), "left behind: {}", all.join(", "));
    Ok(())
}

/// `routedroid-helper doctor`: the findings on stdout, and the changes
/// made with `--repair`.
pub fn run<K: Kernel>(env: &Env<K>, fix: bool) -> Result<()> {
    let findings = if fix {
        let (done, remaining) = repair(env)?;
        done.iter().for_each(|change| println!("done: {change}"));
        remaining
    } else {
        inspect(env)?
    };
    for finding in &findings {
        let warning = if finding.warning { "warning: " } else { "" };
        println!("{warning}{}: {}", finding.subject, finding.problem);
        let verb = if fix { "failed" } else { "would" };
        finding
            .repair
            .iter()
            .for_each(|change| println!("  {verb}: {change}"));
    }
    // Warnings are the host's own setup: said, but nothing Routedroid can repair.
    let problems = findings.iter().filter(|f| !f.warning).count();
    ensure!(problems == 0, "{problems} problem(s)");
    println!("nothing to repair");
    Ok(())
}

/// Changes nothing.
pub fn inspect<K: Kernel>(env: &Env<K>) -> Result<Vec<Finding>> {
    let mut findings = leftovers(env)?;
    findings.extend(in_the_way(env)?);
    Ok(findings)
}

/// The changes made, and what is still wrong afterwards.
pub fn repair<K: Kernel>(env: &Env<K>) -> Result<(Vec<String>, Vec<Finding>)> {
    let (done, mut remaining) = leftover::sweep(env, &Records::lock(&env.state_dir)?)?;
    remaining.extend(in_the_way(env)?);
    Ok((done, remaining))
}

fn leftovers<K: Kernel>(env: &Env<K>) -> Result<Vec<Finding>> {
    let found = leftover::find(env, &Records::lock(&env.state_dir)?)?;
    Ok(found.iter().map(Leftover::finding).collect())
}

/// The host's own firewall, which only a person can change.
fn in_the_way<K: Kernel>(env: &Env<K>) -> Result<Vec<Finding>> {
    let drops = env.kernel.forward_drops()?.into_iter();
    Ok(drops
        .map(|drop| Finding {
            subject: drop.subject(),
            problem: format!(
                "drops forwarded traffic by default, so the phones' TCP and UDP too (ping may \
                 still pass); let them through: {}",
                drop.advice()
            ),
            warning: true,
            repair: vec![],
        })
        .collect())
}

#[cfg(test)]
mod tests;
