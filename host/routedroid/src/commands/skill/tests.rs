use super::target::{Roots, chosen};
use super::*;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("routedroid-skill-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_skill_has_its_name_and_our_marker() {
    assert!(SKILL.starts_with("---\nname: routedroid\ndescription: "));
    assert!(SKILL.contains(MARKER));
}

#[test]
fn install_is_repeatable_and_uninstall_removes_it() {
    let dir = scratch("cycle");
    let path = dir.join("routedroid/SKILL.md");
    assert_eq!(install(&path, false).unwrap(), Action::Installed);
    assert_eq!(install(&path, false).unwrap(), Action::Unchanged);
    std::fs::write(&path, format!("{MARKER} -->\nan older release's")).unwrap();
    assert_eq!(install(&path, false).unwrap(), Action::Updated);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SKILL);
    assert_eq!(uninstall(&path, false).unwrap(), Action::Removed);
    assert!(!dir.join("routedroid").exists());
    assert_eq!(uninstall(&path, false).unwrap(), Action::NotInstalled);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn someone_elses_file_is_left_alone_unless_forced() {
    let dir = scratch("theirs");
    let path = dir.join("SKILL.md");
    std::fs::write(&path, "mine").unwrap();
    assert_eq!(install(&path, false).unwrap(), Action::Refused);
    assert_eq!(uninstall(&path, false).unwrap(), Action::Refused);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
    assert_eq!(install(&path, true).unwrap(), Action::Updated);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_link_is_replaced_not_written_through() {
    let dir = scratch("link");
    let (theirs, path) = (dir.join("theirs.md"), dir.join("SKILL.md"));
    std::fs::write(&theirs, format!("{MARKER} -->")).unwrap();
    std::os::unix::fs::symlink(&theirs, &path).unwrap();
    assert_eq!(install(&path, false).unwrap(), Action::Refused);
    assert_eq!(install(&path, true).unwrap(), Action::Updated);
    assert!(!path.is_symlink());
    assert_ne!(std::fs::read_to_string(&theirs).unwrap(), SKILL);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn installs_for_the_agents_found_else_for_all() {
    let dir = scratch("agents");
    let roots = Roots {
        base: dir.clone(),
        claude: dir.join(".claude"),
    };
    let agents = |asked: &[Agent], installing| -> Vec<Agent> {
        chosen(&roots, asked, installing)
            .into_iter()
            .filter_map(|t| t.agent)
            .collect()
    };
    assert_eq!(agents(&[], true), [Agent::Claude, Agent::Agents]);
    std::fs::create_dir(dir.join(".codex")).unwrap();
    assert_eq!(agents(&[], true), [Agent::Agents]);
    assert_eq!(agents(&[], false), [Agent::Claude, Agent::Agents]);
    assert_eq!(agents(&[Agent::Claude], true), [Agent::Claude]);
    std::fs::remove_dir_all(dir).unwrap();
}
