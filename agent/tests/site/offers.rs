//! Assignment and observation are separate inputs. Neither discovery order
//! nor the machine running the controller participates in endpoint choice.
use super::{Inventory, PC};

// Run the portable implementation even when the agent is built without
// the optional controller feature.
#[path = "../../controller-core/src/placement.rs"]
mod placement;
use placement::{Access, Assignment, Grant, Offer, Origin, Probe, Route};

fn access<'a>(
    site: &'a Inventory,
    offers: &[Offer<'a>],
    granted: bool,
    gateway_required: bool,
    gateway_ready: bool,
) -> Access<'a> {
    let binding = &site.bindings["personal-chat"];
    let target = Assignment {
        alias: "personal-chat",
        node: &binding.machine,
        model: &binding.model,
        revision: binding.revision,
        gateway: gateway_required.then_some("gateway"),
    };
    let route = target.gateway.map_or(Route::Direct, Route::Gateway);
    let grant = granted.then_some(Grant {
        alias: target.alias,
        revision: target.revision,
        route,
        expires_at: 10,
    });
    let probe = Probe {
        active: target,
        reachable: gateway_ready,
        fresh: true,
    };
    placement::resolve(target, offers, grant, Some(probe), 1, true)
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
        origin: Origin::Verified(node),
        ready: true,
    };
    let mut offers = [offer("pc-a"), offer("pc-b")];
    fn direct<'a>(site: &'a Inventory, offers: &[Offer<'a>]) -> Access<'a> {
        access(site, offers, true, false, false)
    }
    assert_eq!(
        direct(&site, &offers),
        Available {
            provider: "pc-a",
            origin: Origin::Verified("pc-a"),
            route: Route::Direct
        }
    );
    offers.reverse();
    assert_eq!(
        direct(&site, &offers),
        Available {
            provider: "pc-a",
            origin: Origin::Verified("pc-a"),
            route: Route::Direct
        }
    );
    assert_eq!(access(&site, &offers, false, false, false), Denied);
    assert_eq!(access(&site, &offers, true, true, false), Waiting);
    assert_eq!(
        access(&site, &offers, true, true, true),
        Available {
            provider: "pc-a",
            origin: Origin::Verified("pc-a"),
            route: Route::Gateway("gateway")
        }
    );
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
    assert_eq!(
        direct(&site, &offers),
        Available {
            provider: "pc-b",
            origin: Origin::Verified("pc-b"),
            route: Route::Direct
        }
    );
    offers.reverse();
    assert_eq!(
        direct(&site, &offers),
        Available {
            provider: "pc-b",
            origin: Origin::Verified("pc-b"),
            route: Route::Direct
        }
    );
}
