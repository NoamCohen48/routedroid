//! Applying a session, deny-first: the firewall exists before anything
//! forwards, the phone's egress before it can send, and the route that
//! attracts traffic comes last. Every step is exclusive: it fails on an
//! object that exists already, whoever's it is, rather than taking it over.

use anyhow::{Context, Result};
use tracing::info;

use super::Session;
use crate::forwarding;
use crate::kernel::{HostRoute, Kernel};
use crate::plan::Path;

impl<K: Kernel> Session<K> {
    pub(super) fn apply(&mut self) -> Result<()> {
        let (kernel, plan) = (&self.env.kernel, &self.plan);
        let request = plan.request();
        let (tun, phone_ip) = (&request.tun, plan.phone_ip());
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

        // On a LAN the host's address is already there; behind NAT the TUN
        // carries it, and takes it along when it goes.
        if let Path::Nat { .. } = plan.path() {
            kernel.add_address(index(tun)?, plan.host_ip())?;
            done("address");
        }

        let firewall = plan.firewall();
        kernel.create_firewall(&firewall)?;
        kernel.set_guard(&firewall, &forwarding::guarded(kernel, &self.record)?)?;
        done("firewall");

        forwarding::turn_on(kernel, tun)?;
        for (interface, _) in self.record.claims() {
            // A NAT way out may have gone again; the LAN may not.
            if self.record.lan_if.as_ref() == Some(interface) || kernel.link(interface)?.is_some() {
                forwarding::turn_on(kernel, interface)?;
            }
        }
        done("forwarding");

        if let Path::Lan { lan_if, egress } = plan.path() {
            let lan = index(lan_if)?;
            kernel.add_proxy(lan, phone_ip)?;
            done("proxy");

            kernel.add_egress(egress, lan)?;
            done("egress");
        }

        kernel.add_route(&HostRoute {
            dst: phone_ip,
            oif: index(tun)?,
            src: plan.host_ip(),
        })?;
        done("route");
        Ok(())
    }
}
