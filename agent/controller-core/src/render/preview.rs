//! Site preview uses decoded values before rendering sorts or deduplicates
//! arrays. Keys in a map have no order. The result follows the existing UI.
use super::{decode_site, Value};

/// Report only editable field names. No access, validation of business
/// rules or authority to replace a file is implied by this comparison.
pub fn changes(committed: &Value, desired: &Value) -> Option<Vec<&'static str>> {
    let a = decode_site(committed)?;
    let b = decode_site(desired)?;
    let mut changed = Vec::new();
    macro_rules! compare {
        ($label:literal, $($part:ident).+) => {
            if a.$($part).+ != b.$($part).+ {
                changed.push($label);
            }
        };
    }
    compare!("identity.baseDomain", identity.base_domain);
    compare!("identity.controlPlane", identity.labels.control_plane);
    compare!(
        "identity.controlPlanePrevious",
        identity.labels.control_plane_previous
    );
    compare!("identity.timezone", identity.timezone);
    compare!("network.lanIp", network.lan_ip);
    compare!("network.interface", network.interface);
    compare!("network.gateway", network.gateway);
    compare!("network.wanHost", network.wan_host);
    compare!("network.dhcp.active", network.dhcp.active);
    compare!("network.dhcp.router", network.dhcp.router);
    compare!("network.dhcp.start", network.dhcp.start);
    compare!("network.dhcp.end", network.dhcp.end);
    compare!("network.dhcp.leaseTime", network.dhcp.lease_time);
    compare!("network.dnsUpstreams", network.dns_upstreams);
    compare!("network.dailyResetAt", network.daily_reset_at);
    compare!("mail.sender", mail.sender);
    compare!("mail.alertTo", mail.alert_to);
    compare!("cloudflare.zoneId", cloudflare.zone_id);
    compare!("developer.engineOverride", developer.engine_override);
    compare!("oidc.issuer", oidc.issuer);
    compare!("oidc.clientId", oidc.client_id);
    compare!("oidc.name", oidc.name);
    compare!("commits.author", commits.author);
    compare!("modules.enabled", modules.enabled);
    compare!("modules.web", modules.web);
    compare!("modules.players", modules.players);
    compare!("modules.hiddenProjects", modules.hidden_projects);
    compare!("github.trustedAccounts", github.trusted_accounts);
    Some(changed)
}
