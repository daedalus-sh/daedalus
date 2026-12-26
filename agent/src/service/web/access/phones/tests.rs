//! The whole join over HTTP, in this process: a real controller store with its
//! authority and witness, an owner's real session, and the phone's own code
//! (daedalus_core::joining and invitation). Only the VPN provider is a stand-in.
use super::super::enrollment::tests::{paired_store, post, send, Scratch};
use super::*;
use daedalus_core::wireguard::Remote;
use daedalus_core::{
    identity::Identity,
    invitation::{Challenge, Invitation, Purpose, Receipt},
    joining::{
        Answer, Claimed, Shown, Ticket, Waiting, ASK, CHALLENGE as PAIR_CHALLENGE, CLAIM, PICK_UP,
        REDEEM as PAIR_REDEEM,
    },
    tunnel::enrollment::{LocalKey, PeerConfig},
};
use hyper::Request;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(windows))]
mod meeting;

const ORIGIN: &str = "https://box.example.org";
const PASSWORD: &str = "a long fixture password";

/// What the VPN was asked to do, and whether it answers.
#[derive(Default)]
struct Peers {
    added: Mutex<Vec<String>>,
    removed: Mutex<Vec<String>>,
    down: AtomicBool,
}

struct Fixture {
    gate: Arc<Gate>,
    people: Arc<People>,
    peers: Arc<Peers>,
    owner: Token,
    server: Identity,
    _dir: Scratch,
}

/// None where the test does not run as root, as the authority's record must be.
fn fixture() -> Result<Option<Fixture>> {
    box_with(true)
}
fn box_with(tunnels: bool) -> Result<Option<Fixture>> {
    let server = Identity::generate();
    let mut owner = None;
    let Some((dir, enrollment, people)) = paired_store(&server, |people| {
        let code = people.mint_setup_code(now())?.unwrap();
        let (token, me) = people.setup(&code, "ana", PASSWORD, now())?.unwrap();
        for (name, role) in [("bea", Role::Owner), ("carl", Role::Member)] {
            people.add(&me, name, role, PASSWORD, now())?.unwrap();
        }
        owner = Some(token);
        Ok(())
    })?
    else {
        return Ok(None);
    };
    let peers = Arc::new(Peers::default());
    let (adding, removing) = (peers.clone(), peers.clone());
    let with_vpn = |enrollment: Enrollment| {
        enrollment.with_vpn(
            move |purpose, _, peer| {
                assert!(purpose == Purpose::Device);
                adding.added.lock().unwrap().push(peer.into());
                Ok(Remote {
                    address: "192.0.2.1:7788".parse()?,
                    peer: PeerConfig {
                        client_public_key: peer.into(),
                        address: "10.0.0.2/32".into(),
                        server_public_key: LocalKey::generate().public_key(),
                        preshared_key: None,
                        endpoint: "127.0.0.1:51820".into(),
                        allowed_ips: vec!["192.0.2.1/32".into()],
                    },
                })
            },
            move |_, peer| {
                anyhow::ensure!(!removing.down.load(Ordering::SeqCst), "no answer");
                removing.removed.lock().unwrap().push(peer.into());
                Ok(())
            },
        )
    };
    let enrollment = if tunnels {
        with_vpn(enrollment)
    } else {
        enrollment
    };
    let mut gate = Gate::new(Some(people.clone()), ORIGIN);
    gate.enrollment = Some(Arc::new(enrollment));
    Ok(Some(Fixture {
        gate: Arc::new(gate),
        people,
        peers,
        owner: owner.unwrap(),
        server,
        _dir: dir,
    }))
}

/// The phone, as far as it got.
struct Phone {
    id: Identity,
    tunnel: LocalKey,
    waiting: Waiting,
}

impl Fixture {
    async fn ask(&self, path: &str, token: &Token, form: Option<Value>) -> Result<(u16, Value)> {
        let mut req = match form {
            Some(form) => {
                let mut r = post(&format!("{PREFIX}{path}"), &form);
                r.headers_mut().insert("origin", ORIGIN.parse()?);
                r
            }
            None => Request::get(format!("{PREFIX}{path}")).body(full(""))?,
        };
        let cookie = format!("{COOKIE_SECURE}={}", token.as_str());
        req.headers_mut().insert(header::COOKIE, cookie.parse()?);
        let (status, body) = send(self.gate.clone(), req).await?;
        Ok((status.as_u16(), serde_json::from_slice(&body)?))
    }
    async fn page(&self, path: &str, form: Value) -> Result<(u16, Value)> {
        self.ask(path, &self.owner, Some(form)).await
    }
    async fn list(&self) -> Result<Value> {
        let (status, list) = self.ask("phones", &self.owner, None).await?;
        assert_eq!(status, 200);
        Ok(list)
    }
    async fn offer(&self, user: &str, level: &str) -> Result<(String, Ticket)> {
        let (status, made) = self
            .page("phones/add", json!({"username": user, "level": level}))
            .await?;
        assert_eq!(status, 200, "{made}");
        let ticket = Ticket::parse(made["link"].as_str().unwrap())?;
        Ok((made["id"].as_str().unwrap().into(), ticket))
    }
    /// One of the phone's requests; the refusal's status when it is refused.
    async fn phone<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &impl serde::Serialize,
    ) -> Result<T, u16> {
        let (status, bytes) = send(self.gate.clone(), post(path, body)).await.unwrap();
        if status != StatusCode::OK {
            return Err(status.as_u16());
        }
        Ok(serde_json::from_slice(&bytes).unwrap())
    }
    async fn scan(&self, ticket: Ticket, name: &str) -> Result<Phone, u16> {
        self.scan_as(Identity::generate(), ticket, name).await
    }
    async fn scan_as(&self, id: Identity, ticket: Ticket, name: &str) -> Result<Phone, u16> {
        let tunnel = LocalKey::generate();
        let (ask, asking) = ticket.ask();
        let shown: Shown = self.phone(ASK, &ask).await?;
        let (claim, claiming) = asking
            .claim(&id, &shown, Some(tunnel.public_key()), name.into())
            .unwrap();
        let claimed: Claimed = self.phone(CLAIM, &claim).await?;
        let waiting = claiming.wait(&id, &claimed).unwrap();
        Ok(Phone {
            id,
            tunnel,
            waiting,
        })
    }
    async fn invitation(&self, phone: &Phone) -> Result<Invitation, u16> {
        match self.phone(PICK_UP, &phone.waiting.pick_up).await? {
            Answer::Approved { invitation } => Ok(serde_json::from_str(&invitation).unwrap()),
            Answer::Waiting => Err(202),
            Answer::Declined => Err(410),
        }
    }
    /// From the invitation to the receipt; the phone's bearer digest.
    async fn redeem(&self, phone: &Phone, invitation: Invitation) -> Result<[u8; 32], u16> {
        let digest = phone.id.public_key().to_bytes();
        self.redeem_as(phone, invitation, digest).await?;
        Ok(digest)
    }
    async fn redeem_as(
        &self,
        phone: &Phone,
        invitation: Invitation,
        digest: [u8; 32],
    ) -> Result<(), u16> {
        let site = invitation.site().to_owned();
        let mut attempt = invitation
            .begin(
                &phone.id,
                Purpose::Device,
                &site,
                None,
                Some(phone.tunnel.public_key()),
                now(),
            )
            .unwrap();
        attempt.bind_device_token(digest).unwrap();
        let challenge: Challenge = self.phone(PAIR_CHALLENGE, &attempt.hello()).await?;
        let (proof, pending) = attempt.prove(&phone.id, challenge, now()).unwrap();
        let receipt: Receipt<Remote> = self.phone(PAIR_REDEEM, &proof).await?;
        pending.accept(receipt, now()).unwrap();
        Ok(())
    }
    async fn approve(&self, id: &str, phone: &Phone, password: &str) -> Result<(u16, Value)> {
        let key = phone.id.public_key_hex();
        self.page(
            "phones/approve",
            json!({"id": id, "key": key, "password": password}),
        )
        .await
    }
    /// A phone all the way in.
    async fn join(&self, user: &str, level: &str, name: &str) -> Result<Phone> {
        let (id, ticket) = self.offer(user, level).await?;
        let phone = self.scan(ticket, name).await.unwrap();
        assert_eq!(self.approve(&id, &phone, PASSWORD).await?.0, 200);
        let invitation = self.invitation(&phone).await.unwrap();
        self.redeem(&phone, invitation).await.unwrap();
        Ok(phone)
    }
    fn live(&self, phone: &Phone) -> bool {
        let key = phone.id.public_key().to_bytes();
        let enrollment = self.gate.enrollment.as_ref().unwrap();
        enrollment
            .patient(|host| host.open_link(key, Purpose::Device))
            .is_ok()
    }
}

#[tokio::test]
async fn a_phone_joins_with_a_code_and_one_approval() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let list = f.list().await?;
    assert_eq!(
        list,
        json!({"tunnels": true, "phones": [], "joining": null})
    );
    let (id, ticket) = f.offer("ana", "look").await?;
    assert_eq!(f.list().await?["joining"]["state"], "open");
    let phone = f.scan(ticket, "Ana’s iPhone").await.unwrap();
    let joining = f.list().await?["joining"].take();
    assert_eq!(joining["id"], id.as_str());
    assert_eq!(joining["username"], "ana");
    assert_eq!(joining["state"], "waiting");
    assert_eq!(
        joining["phone"],
        json!({"key": phone.id.public_key_hex(), "name": "Ana’s iPhone",
               "digits": phone.waiting.digits})
    );
    // Waiting is nothing: no grant, no peer, no invitation, no list entry.
    assert_eq!(f.invitation(&phone).await.err(), Some(202));
    assert!(!f.live(&phone) && f.peers.added.lock().unwrap().is_empty());
    assert_eq!(f.list().await?["phones"], json!([]));

    assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 200);
    assert!(!f.live(&phone) && f.peers.added.lock().unwrap().is_empty());
    let invitation = f.invitation(&phone).await.unwrap();
    f.redeem(&phone, invitation).await.unwrap();
    assert!(f.live(&phone));
    assert_eq!(*f.peers.added.lock().unwrap(), [phone.tunnel.public_key()]);
    let list = f.list().await?;
    assert_eq!(list["joining"]["state"], "joined");
    let row = &list["phones"][0];
    assert_eq!(
        (
            &row["name"],
            &row["username"],
            &row["level"],
            &row["leaving"]
        ),
        (
            &json!("Ana’s iPhone"),
            &json!("ana"),
            &json!("look"),
            &json!(false)
        )
    );
    // Spent: neither the ticket nor the invitation says anything again.
    assert_eq!(f.invitation(&phone).await.err(), Some(403));
    Ok(())
}

/// A computer's app on the box's own network, by the conversation it runs. On a
/// box that makes no tunnels too, where one that asks for a tunnel is refused.
#[tokio::test]
async fn a_computer_joins_without_a_tunnel() -> Result<()> {
    use daedalus_core::joining::talk::{Next, Talk};
    for tunnels in [true, false] {
        let Some(f) = box_with(tunnels)? else {
            return Ok(());
        };
        assert_eq!(f.list().await?["tunnels"], tunnels);
        if !tunnels {
            let (_, ticket) = f.offer("ana", "act").await?;
            assert_eq!(f.scan(ticket, "Phone").await.err(), Some(403));
        }
        let (id, ticket) = f.offer("ana", "act").await?;
        let (mut talk, app, mut send) = Talk::begin(&ticket.link()?, "Ana’s Mac", false)?;
        assert_eq!(app, ORIGIN);
        let mut approved = false;
        let joined = loop {
            let body: Value = serde_json::from_str(&send.body)?;
            let answer: Value = f.phone(send.path, &body).await.unwrap();
            let (next, rest) = talk.next(&answer.to_string())?;
            match next {
                Next::Done(joined) => break joined,
                Next::Declined => panic!("declined"),
                Next::Send {
                    send: s,
                    digits,
                    wait,
                } => {
                    if wait && !approved {
                        let shown = f.list().await?["joining"]["phone"].take();
                        assert_eq!(shown["digits"], digits.unwrap());
                        let form = json!({"id": id, "key": shown["key"], "password": PASSWORD});
                        assert_eq!(f.page("phones/approve", form).await?.0, 200);
                        approved = true;
                    }
                    send = s;
                }
            }
            talk = rest.unwrap();
        };
        assert!(joined.tunnel.is_none() && f.peers.added.lock().unwrap().is_empty());
        assert_eq!(f.list().await?["phones"][0]["name"], "Ana’s Mac");
        let row = f.list().await?["phones"][0]["id"].take();
        let (status, answer) = f.page("phones/revoke", json!({ "id": row })).await?;
        assert_eq!((status, &answer["tunnelRemoved"]), (200, &json!(true)));
        assert_eq!(f.list().await?["phones"], json!([]));
    }
    Ok(())
}

#[tokio::test]
async fn a_device_asks_at_the_pages_door_and_its_level_decides() -> Result<()> {
    use super::super::tests::{self as page, HOST, REQUEST_ID};
    use sha2::{Digest, Sha256};
    let Some(f) = fixture()? else { return Ok(()) };
    let mut at = page::fixture("device", "https://controller.invalid");
    Arc::get_mut(&mut at.web).unwrap().access = f.gate.clone();
    let mut tokens = Vec::new();
    for (level, letter) in [("look", "l"), ("act", "a")] {
        let token = format!("ddevice_{}", letter.repeat(43));
        let (id, ticket) = f.offer("ana", level).await?;
        let phone = f.scan(ticket, level).await.unwrap();
        assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 200);
        let invitation = f.invitation(&phone).await.unwrap();
        let digest = Sha256::digest(token.as_bytes()).into();
        f.redeem_as(&phone, invitation, digest).await.unwrap();
        tokens.push(token);
    }
    let ask = |token: String, id: &'static str, cookie: bool| {
        let body =
            json!({"id": id, "version": 1, "revision": "another build", "requestId": REQUEST_ID});
        let mut b = Request::post(format!("/operations/{id}"))
            .header("host", HOST)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json");
        if cookie {
            b = b.header("cookie", format!("{COOKIE_SECURE}={}", f.owner.as_str()));
        }
        let web = at.web.clone();
        async move { page::send(web, b.body(full(body.to_string())).unwrap()).await }
    };
    let (look, act) = (tokens[0].clone(), tokens[1].clone());
    let (read, write, pages) = ("apps.list", "updates.queue_clear", "registry.app_tab");
    let secret = "apps.variable_reveal";
    let refused = |s: StatusCode| [401, 403].contains(&s.as_u16());
    assert!(!refused(ask(look.clone(), read, false).await.status()));
    assert_eq!(ask(look.clone(), write, false).await.status(), 403);
    assert!(!refused(ask(act.clone(), read, false).await.status()));
    assert!(!refused(ask(act.clone(), write, false).await.status()));
    // What the pages use, a device may too; a secret needs the right to act.
    assert!(!refused(ask(look.clone(), pages, false).await.status()));
    assert_eq!(ask(look.clone(), secret, false).await.status(), 403);
    assert!(!refused(ask(act.clone(), secret, false).await.status()));
    // A token nobody holds, and one beside a cookie with no Origin.
    let nobody = format!("ddevice_{}", "n".repeat(43));
    assert_eq!(ask(nobody, read, false).await.status(), 401);
    assert_eq!(ask("else".into(), read, false).await.status(), 403);
    assert_eq!(ask(act.clone(), read, true).await.status(), 403);

    // What the Controller says each may ask is what the door answers.
    for (token, writes) in [(&look, false), (&act, true)] {
        let req = Request::get("/operations/bootstrap")
            .header("host", HOST)
            .header("authorization", format!("Bearer {token}"));
        let res = page::send(at.web.clone(), req.body(full(""))?).await;
        let bytes = res.into_body().collect().await?.to_bytes();
        let said: Value = serde_json::from_slice(&bytes)?;
        let allowed = said["allowed"].as_array().unwrap();
        assert!(said["signedIn"] == true && allowed.contains(&json!(read)));
        assert_eq!(allowed.contains(&json!(write)), writes);
        assert!(allowed.contains(&json!(pages)));
        assert_eq!(allowed.contains(&json!(secret)), writes);
        assert!(said["offers"].as_array().unwrap().contains(&json!(write)));
        // Another level is another reader of what the app kept.
        assert_eq!(said["as"].as_str().unwrap().contains("Act"), writes);
    }

    let list = f.list().await?;
    let row = |r: &&Value| r["name"] == "act";
    let id = list["phones"].as_array().unwrap().iter().find(row).unwrap()["id"].clone();
    assert_eq!(f.page("phones/revoke", json!({ "id": id })).await?.0, 200);
    assert_eq!(ask(act, read, false).await.status(), 401);
    Ok(())
}

#[tokio::test]
async fn a_second_claim_and_another_keys_pick_up_are_refused() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let (_, ticket) = f.offer("ana", "look").await?;
    let again = Ticket::parse(&ticket.link()?)?;
    let phone = f.scan(ticket, "Phone").await.unwrap();
    assert_eq!(f.scan(again, "Thief").await.err(), Some(403));
    let mut stolen = serde_json::to_value(&phone.waiting.pick_up)?;
    stolen["signature"][0] = json!(stolen["signature"][0].as_u64().unwrap() ^ 1);
    assert_eq!(f.phone::<Answer>(PICK_UP, &stolen).await.err(), Some(403));
    // Browser credentials have no place on the phone's requests.
    let mut req = post(PICK_UP, &phone.waiting.pick_up);
    req.headers_mut().insert(header::COOKIE, "x=y".parse()?);
    assert_eq!(send(f.gate.clone(), req).await?.0, 400);
    Ok(())
}

#[tokio::test]
async fn a_wrong_password_approves_nothing_and_the_phone_still_waits() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let (id, ticket) = f.offer("ana", "act").await?;
    let phone = f.scan(ticket, "Phone").await.unwrap();
    for _ in 0..5 {
        assert_eq!(f.approve(&id, &phone, "not it").await?.0, 403);
    }
    // The sixth waits, even with the right one: the same count as a sign-in.
    assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 429);
    assert_eq!(f.invitation(&phone).await.err(), Some(202));
    f.gate.failures.lock().unwrap().clear();
    assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 200);
    assert!(f.invitation(&phone).await.is_ok());
    Ok(())
}

#[tokio::test]
async fn guesses_sent_together_wait_like_guesses_in_turn() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let mut set = tokio::task::JoinSet::new();
    for n in 0..40 {
        // Every door that reads a password, at once: they share the count.
        let guess = format!("wrong guess {n}");
        let (path, form) = match n % 4 {
            0 => ("sign-in", json!({"username": "ana", "password": guess})),
            1 => (
                "password",
                json!({"password": guess, "newPassword": "another long password"}),
            ),
            2 => ("recovery/rotate", json!({"password": guess})),
            _ => ("recovery/revoke", json!({"password": guess})),
        };
        let mut r = post(&format!("{PREFIX}{path}"), &form);
        r.headers_mut().insert("origin", ORIGIN.parse()?);
        let cookie = format!("{COOKIE_SECURE}={}", f.owner.as_str());
        r.headers_mut().insert(header::COOKIE, cookie.parse()?);
        let gate = f.gate.clone();
        set.spawn(async move { send(gate, r).await.unwrap().0.as_u16() });
    }
    let (mut tried, mut waited) = (0, 0);
    while let Some(status) = set.join_next().await {
        match status? {
            401 | 403 => tried += 1,
            429 => waited += 1,
            other => panic!("{other}"),
        }
    }
    // Five are free, and one more may already hold the other slot.
    assert!((5..=6).contains(&tried) && tried + waited == 40, "{tried}");
    // The right one waits too, at each of them.
    for (path, form) in [
        ("sign-in", json!({"username": "ana", "password": PASSWORD})),
        (
            "password",
            json!({"password": PASSWORD, "newPassword": "another long password"}),
        ),
        ("recovery/rotate", json!({"password": PASSWORD})),
        ("recovery/revoke", json!({"password": PASSWORD})),
    ] {
        assert_eq!(f.page(path, form).await?.0, 429, "{path}");
    }
    // A new password that is too short is no guess.
    f.gate.failures.lock().unwrap().clear();
    let short = json!({"password": "x", "newPassword": "short"});
    assert_eq!(f.page("password", short).await?.0, 400);
    assert!(f.gate.failures.lock().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
async fn an_approval_taken_back_ends_the_invitation_it_gave() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let (id, ticket) = f.offer("ana", "act").await?;
    let phone = f.scan(ticket, "Phone").await.unwrap();
    assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 200);
    let invitation = f.invitation(&phone).await.unwrap();
    // The phone is one step further already: it holds a challenge.
    let site = invitation.site().to_owned();
    let tunnel = Some(phone.tunnel.public_key());
    let mut attempt = invitation.begin(&phone.id, Purpose::Device, &site, None, tunnel, now())?;
    attempt.bind_device_token(phone.id.public_key().to_bytes())?;
    let challenge: Challenge = f.phone(PAIR_CHALLENGE, &attempt.hello()).await.unwrap();
    let (proof, _) = attempt.prove(&phone.id, challenge, now())?;
    let declined = f.page("phones/decline", json!({"id": id})).await?;
    assert_eq!(declined.0, 200);
    let redeemed = f.phone::<Receipt<Remote>>(PAIR_REDEEM, &proof).await;
    assert_eq!(redeemed.err(), Some(403));
    assert!(!f.live(&phone) && f.peers.added.lock().unwrap().is_empty());
    assert_eq!(f.list().await?["joining"]["state"], "declined");
    Ok(())
}

#[tokio::test]
async fn an_approval_is_for_the_claim_the_page_showed() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let (first, ticket) = f.offer("ana", "look").await?;
    let phone = f.scan(ticket, "First").await.unwrap();
    // A new code replaced it: the page's old button approves nobody.
    let (second, ticket) = f.offer("ana", "look").await?;
    let other = f.scan(ticket, "Second").await.unwrap();
    assert_eq!(f.approve(&first, &phone, PASSWORD).await?.0, 409);
    assert_eq!(f.approve(&second, &phone, PASSWORD).await?.0, 409);
    assert_eq!(f.invitation(&phone).await.err(), Some(403));
    // Another owner's session can neither see nor approve it.
    let (bea, _) = f.people.sign_in("bea", PASSWORD, now())?.unwrap();
    let (_, theirs) = f.ask("phones", &bea, None).await?;
    assert_eq!(theirs["joining"], Value::Null);
    let form = json!({"id": second, "key": other.id.public_key_hex(), "password": PASSWORD});
    assert_eq!(f.ask("phones/approve", &bea, Some(form)).await?.0, 409);
    // Said no: the phone is told, and an approval comes too late.
    assert_eq!(
        f.page("phones/decline", json!({"id": second})).await?.0,
        200
    );
    assert_eq!(f.invitation(&other).await.err(), Some(410));
    assert_eq!(f.approve(&second, &other, PASSWORD).await?.0, 409);
    Ok(())
}

#[tokio::test]
async fn a_person_changed_on_the_way_gets_no_phone() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let me = f.people.check(&f.owner, now())?.unwrap();
    // Switched off before the approval, and before the redeem.
    let (id, ticket) = f.offer("bea", "act").await?;
    let phone = f.scan(ticket, "Phone").await.unwrap();
    f.people.set_disabled(&me, "bea", true, now())?.unwrap();
    assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 409);
    assert_eq!(
        f.page("phones/add", json!({"username": "bea", "level": "look"}))
            .await?
            .0,
        404
    );
    f.people.set_disabled(&me, "bea", false, now())?.unwrap();
    for lowered in [true, false] {
        let (id, ticket) = f.offer("bea", "act").await?;
        let phone = f.scan(ticket, "Phone").await.unwrap();
        assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 200);
        let invitation = f.invitation(&phone).await.unwrap();
        if lowered {
            f.people.set_role(&me, "bea", Role::Member, now())?.unwrap();
            f.people.set_role(&me, "bea", Role::Owner, now())?.unwrap();
        } else {
            f.people.set_disabled(&me, "bea", true, now())?.unwrap();
        }
        assert_eq!(f.redeem(&phone, invitation).await.err(), Some(403));
        assert!(!f.live(&phone));
    }
    // The approver signing out takes back what they had not finished giving.
    let (id, ticket) = f.offer("carl", "look").await?;
    let phone = f.scan(ticket, "Phone").await.unwrap();
    assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 200);
    let invitation = f.invitation(&phone).await.unwrap();
    f.people.sign_out(&f.owner, now())?;
    assert_eq!(f.redeem(&phone, invitation).await.err(), Some(403));
    assert!(f.peers.added.lock().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
async fn an_invitation_redeems_only_with_the_tunnel_key_that_was_approved() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let (id, ticket) = f.offer("ana", "look").await?;
    let mut phone = f.scan(ticket, "Phone").await.unwrap();
    assert_eq!(f.approve(&id, &phone, PASSWORD).await?.0, 200);
    let invitation = f.invitation(&phone).await.unwrap();
    phone.tunnel = LocalKey::generate();
    assert_eq!(f.redeem(&phone, invitation).await.err(), Some(403));
    Ok(())
}

#[tokio::test]
async fn a_revoke_ends_a_live_phone_and_its_peer() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let phone = f.join("ana", "act", "Phone").await?;
    let kept = f.join("bea", "look", "Other").await?;
    let list = f.list().await?;
    let id = |name: &str| {
        let rows = list["phones"].as_array().unwrap();
        rows.iter().find(|p| p["name"] == name).unwrap()["id"].clone()
    };
    let revoke = |id: Value| f.page("phones/revoke", json!({ "id": id }));
    // The provider does not answer: the access is gone all the same, and the
    // list says what is left to do.
    f.peers.down.store(true, Ordering::SeqCst);
    let (status, answer) = revoke(id("Phone")).await?;
    assert_eq!((status, &answer["tunnelRemoved"]), (200, &json!(false)));
    assert!(!f.live(&phone) && f.live(&kept));
    let left = f.list().await?;
    let row = left["phones"].as_array().unwrap().iter();
    assert_eq!(row.filter(|p| p["leaving"] == true).count(), 1);
    assert_eq!(revoke(id("Phone")).await?.0, 409);
    f.peers.down.store(false, Ordering::SeqCst);
    let (_, answer) = revoke(id("Other")).await?;
    assert_eq!(answer["tunnelRemoved"], true);
    assert!(!f.live(&kept));
    let mut removed = f.peers.removed.lock().unwrap().clone();
    let mut added = f.peers.added.lock().unwrap().clone();
    removed.sort();
    added.sort();
    assert_eq!(removed, added);
    assert_eq!(f.list().await?["phones"], json!([]));
    for bad in ["", "zz", &"0".repeat(64)] {
        assert_eq!(revoke(json!(bad)).await?.0, 409);
    }
    Ok(())
}

#[tokio::test]
async fn a_level_goes_up_with_the_password_and_down_without() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    f.join("ana", "look", "Phone").await?;
    let id = f.list().await?["phones"][0]["id"].take();
    let level = |level: &str, password: &str| {
        f.page(
            "phones/level",
            json!({"id": id, "level": level, "password": password}),
        )
    };
    assert_eq!(level("act", "").await?.0, 403);
    assert_eq!(level("all", PASSWORD).await?.0, 400);
    assert_eq!(f.list().await?["phones"][0]["level"], "look");
    assert_eq!(level("act", PASSWORD).await?.0, 200);
    assert_eq!(f.list().await?["phones"][0]["level"], "act");
    assert_eq!(level("look", "").await?.0, 200);
    assert_eq!(f.list().await?["phones"][0]["level"], "look");
    Ok(())
}

#[tokio::test]
async fn only_an_owner_from_our_own_page_may_ask() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let (carl, _) = f.people.sign_in("carl", PASSWORD, now())?.unwrap();
    let forged = Token::parse(&"A".repeat(43)).unwrap();
    for (token, status) in [(&carl, 403), (&forged, 401)] {
        assert_eq!(f.ask("phones", token, None).await?.0, status);
        for path in ["add", "approve", "decline", "level", "revoke"] {
            let form = json!({"username": "ana", "level": "act", "password": PASSWORD,
                              "key": "0".repeat(64)});
            let (got, _) = f.ask(&format!("phones/{path}"), token, Some(form)).await?;
            assert_eq!(got, status, "{path}");
        }
    }
    let mut req = post(
        &format!("{PREFIX}phones/add"),
        &json!({"username": "ana", "level": "act"}),
    );
    let cookie = format!("{COOKIE_SECURE}={}", f.owner.as_str());
    req.headers_mut().insert(header::COOKIE, cookie.parse()?);
    req.headers_mut()
        .insert("origin", "https://evil.example".parse()?);
    assert_eq!(send(f.gate.clone(), req).await?.0, 403);
    assert_eq!(f.list().await?["joining"], Value::Null);
    Ok(())
}

#[tokio::test]
async fn an_address_is_slowed_down_and_others_are_not() -> Result<()> {
    let Some(f) = fixture()? else { return Ok(()) };
    let ask = |from: &'static str| {
        let mut req = post(ASK, &json!({}));
        req.headers_mut()
            .insert("x-forwarded-for", from.parse().unwrap());
        send(f.gate.clone(), req)
    };
    // The first element is the caller's own word; only Traefik's counts.
    for _ in 0..60 {
        assert_eq!(ask("1.1.1.1, 10.0.0.7").await?.0, 400);
    }
    assert_eq!(ask("2.2.2.2, 10.0.0.7").await?.0, 429);
    assert_eq!(ask("10.0.0.8").await?.0, 400);
    Ok(())
}

/// The box's half of `agent/e2e-join.sh`: this door on a TCP port, for a
/// phone in another process (ios/core/examples/join.rs) and an owner here.
#[tokio::test]
#[ignore = "run by agent/e2e-join.sh, with the phone's library as the client"]
async fn e2e_with_the_phones_library() -> Result<()> {
    let folder = std::path::PathBuf::from(std::env::var("E2E_JOIN")?);
    let f = fixture()?.expect("run as root");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let door = listener.local_addr()?;
    let gate = f.gate.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let gate = gate.clone();
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |req: Request<Incoming>| {
                    let gate = gate.clone();
                    async move {
                        let (parts, body) = req.into_parts();
                        gate.handle(parts, body).await
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(hyper_util::rt::TokioIo::new(socket), service)
                    .await;
            });
        }
    });
    let read = |name: &'static str| {
        let file = folder.join(name);
        async move {
            for _ in 0..600 {
                if let Ok(text) = std::fs::read_to_string(&file) {
                    return text;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            panic!("the phone never wrote {name}");
        }
    };
    let (id, ticket) = f.offer("ana", "look").await?;
    let part = folder.join("code.part");
    std::fs::write(&part, format!("{door}\n{}", ticket.link()?.as_str()))?;
    std::fs::rename(part, folder.join("code"))?;

    let digits = read("digits").await;
    let shown = f.list().await?["joining"]["phone"].take();
    assert_eq!(shown["digits"], digits.as_str());
    assert!(f.peers.added.lock().unwrap().is_empty());
    let form = json!({"id": id, "key": shown["key"], "password": PASSWORD});
    assert_eq!(f.page("phones/approve", form).await?.0, 200);

    let joined = read("joined").await;
    let (key, token) = joined.split_once('\n').unwrap();
    assert_eq!(shown["key"], key);
    let mut digest = [0; 32];
    digest.copy_from_slice(&<sha2::Sha256 as sha2::Digest>::digest(token));
    use daedalus_controller_core::operations::{all, Access};
    let offered = || all().filter(|a| a.browser.is_some() && a.who == Access::Owner);
    let enrollment = f.gate.enrollment.as_ref().unwrap();
    let allowed = || {
        offered()
            .filter(|action| {
                enrollment
                    .patient(|host| host.inspect(|c, at| c.device_operation(&digest, action, at)))
                    .is_ok()
            })
            .count()
    };
    let all = offered().count();
    let look = allowed();
    assert!(look > 0 && look < all, "{look} of {all}");
    let row = f.list().await?["phones"][0].take();
    let raise = json!({"id": row["id"], "level": "act", "password": PASSWORD});
    assert_eq!(f.page("phones/level", raise).await?.0, 200);
    assert_eq!(allowed(), all);
    let revoke = json!({"id": row["id"]});
    assert_eq!(f.page("phones/revoke", revoke).await?.0, 200);
    assert_eq!(allowed(), 0);
    println!("E2E_JOIN_OK: look {look} of {all}, act {all}, revoked 0");
    Ok(())
}
