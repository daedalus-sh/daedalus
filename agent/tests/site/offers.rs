//! Assignment and observation are separate inputs. Neither discovery order
//! nor the machine running the controller participates in endpoint choice.
use super::{Inventory, PC};

struct Offer<'a> {
    node: &'a str,
    model: &'a str,
    revision: u64,
    fresh: bool,
    allowed: bool,
}

#[derive(Debug, PartialEq)]
enum Access<'a> {
    Denied,
    Waiting,
    Available(&'a str),
}

fn access<'a>(
    site: &Inventory,
    offers: &[Offer<'a>],
    granted: bool,
    gateway_required: bool,
    gateway_ready: bool,
) -> Access<'a> {
    let binding = &site.bindings["personal-chat"];
    if !granted {
        return Access::Denied;
    }
    let mut matches = offers.iter().filter(|o| {
        o.node == binding.machine
            && o.model == binding.model
            && o.revision == binding.revision
            && o.fresh
    });
    let Some(offer) = matches.next() else {
        return Access::Waiting;
    };
    if matches.next().is_some() || !offer.allowed {
        return Access::Denied;
    }
    if gateway_required && !gateway_ready {
        return Access::Waiting;
    }
    Access::Available(offer.node)
}

#[test]
fn placement_and_grants_survive_discovery_reordering_and_sleep() {
    use Access::*;
    let mut site = Inventory::read(Some(PC), &["pc-a"]).unwrap();
    let offer = |node| Offer {
        node,
        model: "G",
        revision: 7,
        fresh: true,
        allowed: true,
    };
    let mut offers = [offer("pc-a"), offer("pc-b")];
    let direct =
        |site: &Inventory, offers: &[Offer<'static>]| access(site, offers, true, false, false);
    assert_eq!(direct(&site, &offers), Available("pc-a"));
    offers.reverse();
    assert_eq!(direct(&site, &offers), Available("pc-a"));
    assert_eq!(access(&site, &offers, false, false, false), Denied);
    assert_eq!(access(&site, &offers, true, true, false), Waiting);
    assert_eq!(access(&site, &offers, true, true, true), Available("pc-a"));
    offers[1].fresh = false;
    assert_eq!(direct(&site, &offers), Waiting);
    offers[1].fresh = true;
    offers[1].allowed = false;
    assert_eq!(direct(&site, &offers), Denied);
    offers[1].allowed = true;
    let other = Inventory::read(Some(&PC.replace("pc-a", "pc-b")), &["pc-b"]).unwrap();
    site.nodes.extend(other.nodes);
    let binding = site.bindings.get_mut("personal-chat").unwrap();
    binding.machine = "pc-b".into();
    binding.revision += 1;
    assert_eq!(direct(&site, &offers), Waiting);
    offers[0].revision = 8;
    assert_eq!(direct(&site, &offers), Available("pc-b"));
    offers.reverse();
    assert_eq!(direct(&site, &offers), Available("pc-b"));
}
