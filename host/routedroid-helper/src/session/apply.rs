//! Applying a session, deny-first: the firewall exists before anything
//! forwards, the phone's egress before it can send, and the route that
//! attracts traffic comes last. Every step is exclusive: it fails on an
//! object that exists already, whoever's it is, rather than taking it over.

use anyhow::{Context, Result};
use tracing::info;

use super::Session;
use crate::forwarding;
use crate::kernel::{HostRoute, Kernel};

impl<K: Kernel> Session<K> {
    pub(super) fn apply(&mut self) -> Result<()> {
        let (kernel, plan) = (&self.env.kernel, &self.plan);
        let request = plan.request();
        let (tun, lan_if, phone_ip) = (&request.tun, &request.lan_if, request.phone_ip);
        let index = |name| -> Result<u32> {
            let link = kernel.link(name)?;
            Ok(link.with_context(|| format!("{name} is gone"))?.index)
        };
        let done = |step: &str| {
            info!(session = %plan.session(), step, "applied");
            self.env.hook.at(&format!("applied:{step}"));
        };

        self.tun = Some(kernel.create_tun(tun, &plan.session().tag(), request.mtu)?);
        done("tun");

        let firewall = plan.firewall();
        kernel.create_firewall(&firewall)?;
        let guard = self.record.lan_forwarding.is_ours(kernel)?;
        kernel.set_guard(&firewall, guard)?;
        done("firewall");

        forwarding::turn_on(kernel, tun)?;
        forwarding::turn_on(kernel, lan_if)?;
        done("forwarding");

        let lan = index(lan_if)?;
        kernel.add_proxy(lan, phone_ip)?;
        done("proxy");

        kernel.add_egress(plan.egress(), lan)?;
        done("egress");

        kernel.add_route(&HostRoute {
            dst: phone_ip,
            oif: index(tun)?,
            src: plan.host_ip(),
        })?;
        done("route");
        Ok(())
    }
}
