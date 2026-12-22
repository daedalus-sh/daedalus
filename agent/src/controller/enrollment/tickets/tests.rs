use super::*;
use daedalus_core::{
    joining::{Ticket, Waiting},
    wireguard::wg_key,
};

const ME: [u8; 32] = [4; 32];
const AT: i64 = 1000;

fn whom() -> For {
    For {
        person: 1,
        role: Role::Owner,
        level: Level::Look,
    }
}
fn made(t: &mut Tickets, box_: &Identity, session: [u8; 32], now: i64) -> (Ticket, String) {
    let ticket = Ticket::new("https://box.example.org", box_).unwrap();
    let id = t.open(session, whom(), ticket.id(), now).unwrap();
    (ticket, id)
}
/// What the phone does up to its digits.
fn scan(
    t: &mut Tickets,
    box_: &Identity,
    ticket: Ticket,
    phone: &Identity,
    now: i64,
) -> Result<Waiting> {
    let (ask, asking) = ticket.ask();
    ensure!(t.unclaimed(&ask.ticket, now), "refused");
    let shown = ask.answer(box_)?;
    let (claim, claiming) = asking.claim(phone, &shown, Some(wg_key(&[7; 32])), "Phone".into())?;
    claiming.wait(phone, &t.claim(&claim, box_, now)?)
}
fn copy(ticket: &Ticket) -> Ticket {
    Ticket::parse(&ticket.link().unwrap()).unwrap()
}
fn invitation(box_: &Identity, key: &[u8; 32]) -> Invitation {
    Invitation::new(
        box_,
        Scope {
            site: "s".into(),
            epoch: "e".into(),
            generation: 1,
            person: 1,
            role: "owner".into(),
            purpose: Purpose::Device,
            key: *key,
            remote: true,
            expires: AT + 600,
        },
    )
}
fn state(t: &mut Tickets, now: i64) -> &'static str {
    t.view(&ME, now).map_or("none", |v| v.state)
}

#[test]
fn one_approval_for_the_phone_whose_digits_the_page_shows() {
    let (box_, phone) = (Identity::generate(), Identity::generate());
    let key = phone.public_key().to_bytes();
    let mut t = Tickets::default();
    let (ticket, id) = made(&mut t, &box_, ME, AT);
    assert_eq!(state(&mut t, AT), "open");
    let waiting = scan(&mut t, &box_, ticket, &phone, AT + 1).unwrap();
    let view = t.view(&ME, AT + 1).unwrap();
    assert_eq!(
        view.joiner,
        Some((hex::encode(key), "Phone".into(), waiting.digits.clone()))
    );
    let pick = |t: &mut Tickets, now| t.pick_up(&waiting.pick_up, &box_, now);
    assert!(matches!(pick(&mut t, AT + 2), Ok(Answer::Waiting)));
    assert!(!t.approved(&key, None, AT + 2));

    // Not another key, another ticket or another session's page.
    let never = |_: &For, _: &Claimant<'_>| -> Result<Invitation> { panic!("issued") };
    assert!(t.approve(&ME, &id, &[9; 32], AT + 2, never).is_err());
    assert!(t.approve(&ME, "other", &key, AT + 2, never).is_err());
    assert!(t.approve(&[5; 32], &id, &key, AT + 2, never).is_err());
    assert!(t.view(&[5; 32], AT + 2).is_none());
    // A refusal by the store leaves it waiting.
    assert!(t
        .approve(&ME, &id, &key, AT + 2, |_, _| anyhow::bail!("refused"))
        .is_err());
    assert_eq!(state(&mut t, AT + 2), "waiting");

    t.approve(&ME, &id, &key, AT + 3, |w, c| {
        assert!(w.level == Level::Look && *c.key == key && c.name == "Phone" && c.tunnel);
        Ok(invitation(&box_, c.key))
    })
    .unwrap();
    assert!(t.approve(&ME, &id, &key, AT + 3, never).is_err());
    // Being let in: too late to take the approval back.
    let peer = wg_key(&[7; 32]);
    assert!(!t.enter(&key, Some(&wg_key(&[8; 32])), AT + 3));
    assert!(t.enter(&key, Some(&peer), AT + 3) && !t.decline(&ME, &id, AT + 3));
    t.left_out(&key);
    // The answer can be asked for again: the reply may be lost on the way.
    for _ in 0..2 {
        assert!(matches!(pick(&mut t, AT + 4), Ok(Answer::Approved { .. })));
    }
    assert!(t.approved(&key, Some(&wg_key(&[7; 32])), AT + 4));
    assert!(!t.approved(&key, Some(&wg_key(&[8; 32])), AT + 4));
    t.joined(&key);
    assert!(pick(&mut t, AT + 5).is_err() && !t.approved(&key, None, AT + 5));
    assert_eq!(state(&mut t, AT + 5), "joined");
}

#[test]
fn an_approval_taken_back_lets_nobody_in() {
    let (box_, phone) = (Identity::generate(), Identity::generate());
    let key = phone.public_key().to_bytes();
    let mut t = Tickets::default();
    let (ticket, id) = made(&mut t, &box_, ME, AT);
    let waiting = scan(&mut t, &box_, ticket, &phone, AT).unwrap();
    t.approve(&ME, &id, &key, AT, |_, c| Ok(invitation(&box_, c.key)))
        .unwrap();
    assert!(!t.decline(&[5; 32], &id, AT) && t.decline(&ME, &id, AT));
    assert_eq!(state(&mut t, AT), "declined");
    assert!(!t.approved(&key, None, AT) && !t.enter(&key, None, AT));
    let said = t.pick_up(&waiting.pick_up, &box_, AT);
    assert!(matches!(said, Ok(Answer::Declined)));
}

#[test]
fn a_second_claim_and_a_broken_one_are_refused() {
    let (box_, phone, other) = (
        Identity::generate(),
        Identity::generate(),
        Identity::generate(),
    );
    let mut t = Tickets::default();
    let (ticket, id) = made(&mut t, &box_, ME, AT);
    // Signed by nobody: the ticket stays with the phone that holds it.
    let (ask, asking) = copy(&ticket).ask();
    let (mut claim, _) = asking
        .claim(
            &other,
            &ask.answer(&box_).unwrap(),
            Some(wg_key(&[7; 32])),
            "Other".into(),
        )
        .unwrap();
    claim.key = phone.public_key().to_bytes();
    assert!(t.claim(&claim, &box_, AT).is_err());
    // A tunnel key that is no key, signed or not.
    for peer in ["x".into(), wg_key(&[0; 32])] {
        let (ask, asking) = copy(&ticket).ask();
        let (claim, _) = asking
            .claim(&other, &ask.answer(&box_).unwrap(), Some(peer), "O".into())
            .unwrap();
        assert!(t.claim(&claim, &box_, AT).is_err());
    }
    // Both asked before either claimed: the second to claim loses.
    let asked = |id: &Identity| {
        let (ask, asking) = copy(&ticket).ask();
        let shown = ask.answer(&box_).unwrap();
        asking
            .claim(id, &shown, Some(wg_key(&[7; 32])), "P".into())
            .unwrap()
            .0
    };
    let (first, second) = (asked(&phone), asked(&other));
    assert!(t.claim(&first, &box_, AT).is_ok());
    assert!(t.claim(&second, &box_, AT).is_err());
    assert!(t.claim(&first, &box_, AT).is_err());
    assert!(scan(&mut t, &box_, copy(&ticket), &other, AT).is_err());
    let shown = t.view(&ME, AT).unwrap().joiner.unwrap();
    assert_eq!(shown.0, phone.public_key_hex());
    // Said no: the phone hears it, and the ticket never opens again.
    assert!(!t.decline(&[5; 32], &id, AT));
    assert!(t.decline(&ME, &id, AT));
    assert!(t.claim(&second, &box_, AT).is_err());
    assert_eq!(state(&mut t, AT), "declined");
}

#[test]
fn only_the_key_that_claimed_picks_up() {
    let (box_, phone, other) = (
        Identity::generate(),
        Identity::generate(),
        Identity::generate(),
    );
    let mut t = Tickets::default();
    let (ticket, _) = made(&mut t, &box_, ME, AT);
    let (theirs, _) = made(&mut t, &box_, [5; 32], AT);
    let ours = scan(&mut t, &box_, ticket, &phone, AT).unwrap();
    let theirs = scan(&mut t, &box_, theirs, &other, AT).unwrap();
    let mut forged = serde_json::to_value(&theirs.pick_up).unwrap();
    forged["ticket"] = serde_json::to_value(ours.pick_up.ticket).unwrap();
    let forged: PickUp = serde_json::from_value(forged).unwrap();
    assert!(t.pick_up(&forged, &box_, AT).is_err());
    assert!(t.pick_up(&ours.pick_up, &box_, AT).is_ok());
    assert!(t.pick_up(&theirs.pick_up, &box_, AT).is_ok());
}

#[test]
fn everything_expires_and_a_new_ticket_ends_the_last() {
    let (box_, phone) = (Identity::generate(), Identity::generate());
    let key = phone.public_key().to_bytes();
    let mut t = Tickets::default();
    let (ticket, _) = made(&mut t, &box_, ME, AT);
    let late = AT + TICKET_SECONDS;
    assert!(scan(&mut t, &box_, copy(&ticket), &phone, late).is_err());
    let (ticket, id) = made(&mut t, &box_, ME, AT);
    let waiting = scan(&mut t, &box_, copy(&ticket), &phone, late - 1).unwrap();
    let issue = |_: &For, c: &Claimant<'_>| Ok(invitation(&box_, c.key));
    // The page's approval of a claim that a new code replaced.
    let (_, _) = made(&mut t, &box_, ME, late - 1);
    assert!(t.approve(&ME, &id, &key, late - 1, issue).is_err());
    assert!(t.pick_up(&waiting.pick_up, &box_, late - 1).is_err());
    // Too late, and with a clock set back.
    for now in [late, AT - 1] {
        let (ticket, id) = made(&mut t, &box_, ME, AT);
        scan(&mut t, &box_, ticket, &phone, AT).unwrap();
        assert!(t.approve(&ME, &id, &key, now, issue).is_err());
    }
    // Approved at the last second: a minute to pick up, then nothing.
    let (ticket, id) = made(&mut t, &box_, ME, AT);
    let waiting = scan(&mut t, &box_, ticket, &phone, AT).unwrap();
    t.approve(&ME, &id, &key, late - 1, issue).unwrap();
    assert!(t.pick_up(&waiting.pick_up, &box_, late + 58).is_ok());
    let peer = wg_key(&[7; 32]);
    assert!(t.approved(&key, Some(&peer), late + 58));
    assert!(t.pick_up(&waiting.pick_up, &box_, late + 59).is_err());
    assert!(!t.approved(&key, Some(&peer), late + 59));
}

#[test]
fn tickets_and_addresses_are_limited() {
    let box_ = Identity::generate();
    let mut t = Tickets::default();
    for n in 0..16 {
        made(&mut t, &box_, [n; 32], AT);
    }
    assert!(t.open([99; 32], whom(), [1; 32], AT).is_err());
    // One's own is replaced, never counted twice.
    made(&mut t, &box_, [3; 32], AT);
    assert!(t
        .open([99; 32], whom(), [1; 32], AT + TICKET_SECONDS)
        .is_ok());

    assert!((0..PER_MINUTE).all(|_| t.admit("a", AT)));
    assert!(!t.admit("a", AT) && !t.admit("a", AT + 59));
    assert!(t.admit("b", AT) && t.admit("a", AT + 60));
    for n in 0..ADDRESSES {
        t.admit(&n.to_string(), AT + 60);
    }
    // Full: a phone that asked for nothing yet still gets in, and one that
    // asked too much is not forgotten for it.
    assert!((0..=PER_MINUTE).any(|_| !t.admit("loud", AT + 61)));
    assert!(t.admit("one more", AT + 61) && !t.admit("loud", AT + 61));
    assert!(t.asked.len() <= ADDRESSES);
}
