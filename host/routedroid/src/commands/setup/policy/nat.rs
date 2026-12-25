//! The policy's `[nat]` section, as `setup` edits it.

use serde::Deserialize;

use super::quote;

/// Every interface, in the policy's words.
const ANY: &str = "*";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nat {
    interfaces: Vec<String>,
    #[serde(default)]
    subnet: Option<String>,
}

/// Let phones out of every interface, unless a `[nat]` is there already: one
/// that lists interfaces is not widened. Whether that changed anything.
pub fn allow(section: &mut Option<Nat>) -> bool {
    let changed = section.is_none();
    section.get_or_insert_with(|| Nat {
        interfaces: vec![ANY.into()],
        subnet: None,
    });
    changed
}

impl Nat {
    pub fn render(&self) -> String {
        let interfaces: Vec<String> = self.interfaces.iter().map(|i| quote(i)).collect();
        let mut text = format!("\n[nat]\ninterfaces = [{}]\n", interfaces.join(", "));
        if let Some(subnet) = &self.subnet {
            text += &format!("subnet = {}\n", quote(subnet));
        }
        text
    }
}
