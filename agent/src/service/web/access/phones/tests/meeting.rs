//! A phone joining by the home's code, whole: the owner's page over its own
//! door (access/meeting.rs), the phone's code from the shared core, the real
//! meeting server on loopback between them, and then its grant with no
//! digits and nothing to approve.
use super::*;
use crate::controller::{
    link::{Limits, Registry},
    meeting::{Home, Meetings},
};
use crate::ipc::rpc::Events;
use crate::meeting::Server;
use daedalus_core::meeting::{
    code::Code,
    room,
    talk::{Answer as Said, Me, System, Whose},
};
use std::time::Duration;

struct Meets {
    f: Fixture,
    server: Server,
    _program: meet::Running,
}

async fn meets() -> Result<Option<Meets>> {
    let Some(mut f) = fixture()? else {
        return Ok(None);
    };
    let at = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let url = format!("http://localhost:{}", at.port());
    let config = json!({
        "listen": at.to_string(), "url": url, "metrics": "127.0.0.1:0",
        "homes": [f.server.public_key_hex()],
    });
    let _program = meet::start(serde_json::from_value(config)?).await?;
    let keys = Arc::new(crate::controller::rotation::Keys::fixed(&f.server)?);
    let home = Home {
        who: Arc::new(crate::controller::who::Home::open(&f._dir.0, keys.clone())),
        keys,
        name: "The House".into(),
        origin: ORIGIN.into(),
        at: Box::new(|| vec!["box.example.org:7788".into()]),
        number: f._dir.0.join("number"),
    };
    let registry = Registry::new(Arc::new(Events::default()), Limits::default())
        .with_meetings(Meetings::new(home, Server::at(&url)));
    Arc::get_mut(&mut f.gate).unwrap().registry = Some(Arc::new(registry));
    Ok(Some(Meets {
        f,
        server: Server::at(&url),
        _program,
    }))
}

/// How the phone came out: its key, the home's address, and what both know.
type Met = Result<(Identity, Ticket)>;

impl Meets {
    /// The phone, on a thread of its own, from the link in the QR code.
    fn phone(&self, now: &Value, whose: Whose) -> tokio::task::JoinHandle<Met> {
        let (_, code) = Code::read_link(now["link"].as_str().unwrap()).unwrap();
        let post = self.server.post(Arc::default());
        tokio::task::spawn_blocking(move || {
            let id = Identity::generate();
            let me = Me {
                id: &id,
                name: "Ana’s iPhone",
                system: System::Ios,
                address: None,
            };
            let meeting = room::join(post, code, me)?;
            let app = meeting.met.address.as_ref().unwrap().reach.address.clone();
            let pin = crate::identity::digest(&meeting.met.card.key.0);
            let secret = meeting.met.secret();
            meeting.answer(Said { whose, pass: None })?;
            Ok((id, Ticket::shared(&app, pin, secret)?))
        })
    }
    async fn now(&self) -> Result<Value> {
        let (status, mut answer) = self.f.ask("meeting", &self.f.owner, None).await?;
        assert_eq!((status, &answer["on"]), (200, &json!(true)));
        Ok(answer["now"].take())
    }
    async fn until(&self, stage: &str) -> Result<Value> {
        for _ in 0..200 {
            let now = self.now().await?;
            if now["stage"] == stage {
                return Ok(now);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never {stage}: {}", self.now().await?["stage"]);
    }
    async fn show(&self) -> Result<Value> {
        let (status, mut answer) = self.f.page("meeting/show", json!({})).await?;
        assert_eq!((status, &answer["now"]["stage"]), (200, &json!("open")));
        Ok(answer["now"].take())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_joins_by_the_homes_code_with_no_digits() -> Result<()> {
    let Some(m) = meets().await? else {
        return Ok(());
    };
    let f = &m.f;
    assert_eq!(m.now().await?, Value::Null);
    let phone = m.phone(&m.show().await?, Whose::Mine);
    let met = m.until("met").await?;
    let them = &met["them"];
    assert_eq!(
        (&them["name"], &them["system"], &them["phone"]),
        (&json!("Ana’s iPhone"), &json!("ios"), &json!(true))
    );
    // Another password, no level, another key: nothing is decided.
    let mine = |key: &Value, password: &str, level: &str| json!({"id": met["id"], "key": key, "password": password, "level": level});
    for (form, status) in [
        (mine(&them["key"], "not it", "act"), 403),
        (mine(&them["key"], PASSWORD, "all"), 400),
        (mine(&json!("ab".repeat(32)), PASSWORD, "act"), 409),
    ] {
        assert_eq!(f.page("meeting/mine", form).await?.0, status);
        assert_eq!(m.now().await?["stage"], "met");
    }
    let yes = f.page("meeting/mine", mine(&them["key"], PASSWORD, "act"));
    assert_eq!(yes.await?.0, 200);
    let (id, ticket) = phone.await??;
    m.until("joined").await?;
    assert_eq!(them["key"], id.public_key_hex());
    // Said yes to, and nothing is granted before the phone takes it.
    assert_eq!(f.list().await?["phones"], json!([]));

    // The rest runs by itself, on the join a phone does today.
    let phone = f.scan_as(id, ticket, "Ana’s iPhone").await.unwrap();
    assert_eq!(f.list().await?["joining"], Value::Null);
    let invitation = f.invitation(&phone).await.unwrap();
    f.redeem(&phone, invitation).await.unwrap();
    assert!(f.live(&phone));
    let row = &f.list().await?["phones"][0];
    assert_eq!(
        (&row["name"], &row["username"], &row["level"]),
        (&json!("Ana’s iPhone"), &json!("ana"), &json!("act"))
    );
    Ok(())
}

/// What the two share lets in the phone that was met, and no other key; a no
/// on either side, a member's session and a stranger's give nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_no_or_another_key_gets_no_phone_in() -> Result<()> {
    let Some(m) = meets().await? else {
        return Ok(());
    };
    let f = &m.f;
    for refuse in [true, false] {
        let whose = if refuse { Whose::Mine } else { Whose::Nobodys };
        let phone = m.phone(&m.show().await?, whose);
        let met = m.until("met").await?;
        let form = json!({"id": met["id"], "key": met["them"]["key"],
                          "password": PASSWORD, "level": "look"});
        let path = if refuse {
            "meeting/refuse"
        } else {
            "meeting/mine"
        };
        assert_eq!(f.page(path, form).await?.0, 200);
        assert!(phone.await?.is_err());
        assert!(m.until("ended").await?["why"].is_string());
        assert_eq!(f.list().await?["joining"], Value::Null);
    }
    let phone = m.phone(&m.show().await?, Whose::Mine);
    let met = m.until("met").await?;
    let form = json!({"id": met["id"], "key": met["them"]["key"],
                      "password": PASSWORD, "level": "look"});
    assert_eq!(f.page("meeting/mine", form).await?.0, 200);
    let (_, ticket) = phone.await??;
    m.until("joined").await?;
    // Even one that holds the secret itself.
    assert!(f.scan(ticket, "Ana’s iPhone").await.is_err());
    assert_eq!(f.list().await?["phones"], json!([]));

    let carl = f.people.sign_in("carl", PASSWORD, now())?;
    let carl = carl.unwrap().0;
    for path in ["meeting", "meeting/show"] {
        let form = (path != "meeting").then(|| json!({}));
        assert_eq!(f.ask(path, &carl, form).await?.0, 403);
    }
    Ok(())
}
