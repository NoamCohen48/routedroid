//! Shared test scaffolding.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use routedroid_dhcp::Held;
use routedroid_helper_ipc::{IfName, Uplink};

use crate::env::Env;
use crate::fault::CrashHook;
use crate::kernel::Address;
use crate::kernel::fake::Fake;
use crate::plan::{Facts, Plan, Request};
use crate::policy::Policy;
use crate::records::Records;
use crate::session_id::SessionId;

/// A fresh directory under the system temp dir, removed on drop.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rd-helper-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A fake host: `lan0` (10.0.0.2/24) under a policy allowing 10.0.0.0/24,
/// with private state and policy files.
pub struct Lab {
    pub kernel: Fake,
    pub env: Arc<Env<Fake>>,
    /// Last, so it outlives the sessions that write into it.
    _scratch: Scratch,
}

impl Lab {
    pub fn new() -> Self {
        let scratch = Scratch::new();
        let kernel = Fake::default();
        {
            let mut state = kernel.lock();
            let lan = state.add_link("lan0", None);
            state.addresses.push(Address {
                index: lan,
                addr: "10.0.0.2".parse().unwrap(),
                prefix: 24,
            });
        }
        let policy = scratch.path().join("helper.toml");
        std::fs::write(
            &policy,
            "[[interface]]\nname = \"lan0\"\nphone_addresses = [\"10.0.0.0/24\"]\ndhcp = true\n",
        )
        .unwrap();
        let env = Env {
            kernel: kernel.clone(),
            state_dir: scratch.path().join("state"),
            policy,
            hook: CrashHook::disabled(),
        };
        Self {
            kernel,
            env: Arc::new(env),
            _scratch: scratch,
        }
    }

    pub fn plan(&self, session: u64, tun: &str, phone_ip: &str) -> anyhow::Result<Plan> {
        self.plan_with(session, tun, phone_ip, None)
    }

    /// A NAT phone's plan, with the policy allowing NAT out of `allowed`.
    pub fn nat_plan(&self, session: u64, allowed: &str) -> anyhow::Result<Plan> {
        let policy = format!("[nat]\ninterfaces = [{allowed}]\n");
        std::fs::write(&self.env.policy, policy)?;
        let request = Request {
            link: Uplink::Nat,
            phone_ip: None,
            tun: IfName::new("phone0").unwrap(),
            exact_tun: false,
            mtu: 1400,
            router: None,
            lease: None,
        };
        let facts = Facts::gather(&self.kernel, None, &request.tun)?;
        let policy = Policy::load(&self.env.policy)?;
        Plan::build(SessionId::from_raw(session), request, &policy, &facts)
    }

    /// A plan for a phone that leased `phone_ip` from 10.0.0.1.
    pub fn leased_plan(&self, session: u64, tun: &str, phone_ip: &str) -> anyhow::Result<Plan> {
        self.plan_with(session, tun, phone_ip, Some(held(phone_ip)))
    }

    fn plan_with(
        &self,
        session: u64,
        tun: &str,
        phone_ip: &str,
        lease: Option<Held>,
    ) -> anyhow::Result<Plan> {
        let request = Request {
            link: Uplink::Lan {
                interface: IfName::new("lan0").unwrap(),
            },
            phone_ip: Some(phone_ip.parse().unwrap()),
            tun: IfName::new(tun).unwrap(),
            exact_tun: true,
            mtu: 1400,
            router: lease.as_ref().map(|held| held.server_id),
            lease,
        };
        let lan_if = IfName::new("lan0").unwrap();
        let facts = Facts::gather(&self.kernel, Some(&lan_if), &request.tun)?;
        let policy = Policy::load(&self.env.policy)?;
        Plan::build(SessionId::from_raw(session), request, &policy, &facts)
    }

    /// How many sessions are on record.
    pub fn recorded(&self) -> usize {
        self.records().all().unwrap().len()
    }

    /// Lose every record, as by hand.
    pub fn forget(&self) {
        for (path, _) in self.records().all().unwrap() {
            std::fs::remove_file(path).unwrap();
        }
    }

    fn records(&self) -> Records {
        Records::lock(&self.env.state_dir).unwrap()
    }
}

/// The record of a lease on lan0 for `address` from 10.0.0.1.
pub fn held(address: &str) -> Held {
    Held {
        iface: "lan0".into(),
        client_id: "routedroid:caf60be925035877:020000000001".into(),
        address: address.parse().unwrap(),
        server_id: "10.0.0.1".parse().unwrap(),
        server_mac: "02:00:00:00:00:fe".into(),
    }
}
