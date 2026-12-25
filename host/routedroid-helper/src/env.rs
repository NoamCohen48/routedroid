//! What every session and every sweep share: the kernel, where sessions are
//! recorded, the operator's policy file, and the crash hook.

use std::path::PathBuf;

use crate::fault::CrashHook;

/// On a tmpfs, so records go when the kernel state they describe goes.
pub const DEFAULT_STATE_DIR: &str = "/run/routedroid/sessions";

pub struct Env<K> {
    pub kernel: K,
    pub state_dir: PathBuf,
    pub policy: PathBuf,
    pub hook: CrashHook,
}
