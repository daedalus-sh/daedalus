//! The gate over a real store file, started as a new site starts it.
use super::{bearers::headers, *};
use std::{collections::HashMap, os::unix::fs::DirBuilderExt};

const EPOCH: &str = "e1";
fn token(i: u32, scope: &str, revoked: bool) -> (String, Token) {
    let value = format!("dmcp_test{i}");
    (
        value.clone(),
        Token {
            id: format!("00000000-0000-4000-8000-{i:012}"),
            label: format!(" label {i} "),
            scope: scope.into(),
            token_hash: digest(&value),
            created_at: 1_000_000 * i64::from(i),
            last_used_at: None,
            revoked_at: revoked.then_some(5),
        },
    )
}

struct Tree {
    dir: PathBuf,
    env: HashMap<&'static str, String>,
}
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
/// A new site's store holding `rows`, and the gateway's file.
fn tree(rows: Vec<Token>) -> Tree {
    let dir = std::env::temp_dir().join(crate::util::mint_id());
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("store.sqlite");
    let mut store = Store::open(&file).unwrap();
    let witness = dir.join("witness");
    let seal = || witness::seal(&witness, []).map(drop);
    let enrollment = dir.join("enrollment");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&enrollment)
        .unwrap();
    store.found_site(&enrollment, EPOCH, seal).unwrap();
    for mut row in rows {
        let revoked = row.revoked_at.take();
        store.mcp_mint(&row).unwrap();
        if let Some(at) = revoked {
            witness::add(&witness, &row.id).unwrap();
            assert!(store.mcp_revoke(&row.id, at).unwrap());
        }
    }
    std::fs::write(dir.join("gateway.env"), "MCP_GATEWAY_TOKEN=dmcp_gateway\n").unwrap();
    // The gateway's token for each integration, in a file of its own.
    let files: std::collections::BTreeMap<&str, PathBuf> = ["aoe", "league", "sample"]
        .into_iter()
        .map(|id| {
            let file = dir.join(format!("{id}.env"));
            let var = id.to_uppercase();
            std::fs::write(&file, format!("MCP_{var}_TOKEN=dmcp_{id}\n")).unwrap();
            (id, file)
        })
        .collect();
    let env = HashMap::from([
        ("DAEDALUS_CONTROLLER_STORE", file.display().to_string()),
        (WITNESS, witness.display().to_string()),
        (GATEWAY, dir.join("gateway.env").display().to_string()),
        (GROUPS, serde_json::to_string(&files).unwrap()),
    ]);
    Tree { dir, env }
}

/// One test at a time: the connection is process-wide.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
async fn scoped<T>(t: &Tree, f: impl Future<Output = T>) -> T {
    *STORE.lock().unwrap() = None;
    let out = ENV.scope(t.env.clone(), f).await;
    *STORE.lock().unwrap() = None;
    out
}
use std::future::Future;

/// `f` on a started site, for the tests of the whole door.
pub(in crate::service::web) async fn on_an_owned_site<T>(f: impl Future<Output = T>) -> T {
    let _one = SERIAL.lock().await;
    scoped(&tree(vec![]), f).await
}

#[tokio::test]
async fn the_store_authenticates_and_the_witness_outlives_a_restore() {
    let _one = SERIAL.lock().await;
    let (live, live_row) = token(1, "write", false);
    let (read, read_row) = token(2, "read", false);
    let (gone, gone_row) = token(3, "write", true);
    let t = tree(vec![live_row, read_row, gone_row]);
    scoped(&t, async {
        assert_eq!(ready().await, Ok(()));
        let who = identify("/mcp", &headers(&format!("Bearer {live}")))
            .await
            .ok()
            .unwrap();
        assert_eq!(
            (who.scope, who.actor().as_deref()),
            ("write", Some("mcp:label 1"))
        );
        let who = identify("/mcp", &headers(&format!("Bearer {read}")))
            .await
            .ok()
            .unwrap();
        assert_eq!(who.actor(), None);
        assert_eq!(
            identify("/mcp", &headers(&format!("Bearer {gone}")))
                .await
                .err(),
            Some(Refusal::Unauthorized)
        );
        assert_eq!(
            identify("/mcp", &headers("Bearer dmcp_unknown"))
                .await
                .err(),
            Some(Refusal::Unauthorized)
        );
        let gw = identify("/mcp", &headers("Bearer dmcp_gateway"))
            .await
            .ok()
            .unwrap();
        assert_eq!(gw.id, "gateway");

        // Mint, list, revoke through Settings' three.
        let (fresh, fresh_row) = token(4, "read", false);
        let id = fresh_row.id.clone();
        assert_eq!(mint(fresh_row).await, Ok(()));
        let rows = list().await.unwrap();
        assert_eq!(
            rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>()[0],
            id,
            "newest first"
        );
        assert!(identify("/mcp", &headers(&format!("Bearer {fresh}")))
            .await
            .is_ok());
        assert_eq!(
            revoke("00000000-0000-4000-8000-000000000099".into(), 9).await,
            Ok(false)
        );
        assert_eq!(revoke(id.clone(), 9).await, Ok(true));
        assert_eq!(
            identify("/mcp", &headers(&format!("Bearer {fresh}")))
                .await
                .err(),
            Some(Refusal::Unauthorized)
        );
        assert!(witness::read(&PathBuf::from(&t.env[WITNESS]))
            .unwrap()
            .contains(&id));
        assert_eq!(
            principal_now(Who {
                id: id.clone(),
                label: "x".into(),
                scope: "read",
                group: "server".into()
            })
            .await,
            None
        );
    })
    .await;

    // The store comes back from before the revocation: the row reads live
    // again, and the witness still refuses it.
    let (again, again_row) = token(5, "write", false);
    let witness_path = PathBuf::from(&t.env[WITNESS]);
    witness::add(&witness_path, &again_row.id).unwrap();
    let t2 = tree(vec![again_row]);
    let mut env = t2.env.clone();
    env.insert(WITNESS, witness_path.display().to_string());
    let t2 = Tree {
        dir: t2.dir.clone(),
        env,
    };
    scoped(&t2, async {
        assert_eq!(
            identify("/mcp", &headers(&format!("Bearer {again}")))
                .await
                .err(),
            Some(Refusal::Unauthorized)
        );
        // No witness at all: fail closed.
        let mut env = t2.env.clone();
        env.insert(WITNESS, t2.dir.join("absent").display().to_string());
        let out = ENV
            .scope(env, identify("/mcp", &headers(&format!("Bearer {again}"))))
            .await;
        assert_eq!(out.err(), Some(Refusal::Unavailable));
    })
    .await;
}

/// The gateway's key for a game opens that game alone, and one whose tools only
/// read can change nothing; the key that changes things opens no game.
#[tokio::test]
async fn each_group_has_its_own_gateway_key() {
    let _one = SERIAL.lock().await;
    let (own, row) = token(1, "write", false);
    let t = tree(vec![row]);
    scoped(&t, async {
        let ask = |path: &'static str, key: &str| {
            let sent = headers(&format!("Bearer {key}"));
            async move { identify(path, &sent).await.map(|w| (w.scope, w.actor())) }
        };
        let doors = [
            ("/mcp", "dmcp_gateway", "write", Some("mcp:gateway")),
            ("/mcp/league", "dmcp_league", "read", None),
            ("/mcp/aoe", "dmcp_aoe", "write", Some("mcp/aoe:gateway")),
        ];
        for (path, _, scope, actor) in doors {
            for (own, key, ..) in doors {
                let got = ask(path, key).await;
                let want = if own == path {
                    Ok((scope, actor.map(String::from)))
                } else {
                    Err(Refusal::Unauthorized)
                };
                assert_eq!(got, want, "{key} at {path}");
            }
            // A token made in Settings opens every group, by its own scope.
            assert_eq!(ask(path, &own).await.unwrap().0, "write");
        }
    })
    .await;
    // Without the list, or with one that does not read, no game opens.
    for files in [None, Some("{"), Some(r#"{"league":"league.env"}"#)] {
        let mut env = t.env.clone();
        env.remove(GROUPS);
        env.extend(files.map(|f| (GROUPS, f.to_owned())));
        *STORE.lock().unwrap() = None;
        let sent = headers("Bearer dmcp_league");
        let out = ENV.scope(env, identify("/mcp/league", &sent)).await;
        assert_eq!(out.err(), Some(Refusal::Unauthorized), "{files:?}");
    }
    *STORE.lock().unwrap() = None;
}

#[tokio::test]
async fn without_a_family_no_token_passes() {
    let _one = SERIAL.lock().await;
    let (live, _) = token(1, "write", false);
    // A store that never had the family, and one that cannot be read:
    // nobody, not even the gateway.
    let t = tree(vec![]);
    let empty = t.dir.join("empty.sqlite");
    drop(Store::open(&empty).unwrap());
    let garbage = t.dir.join("garbage.sqlite");
    std::fs::write(&garbage, [7; 4096]).unwrap();
    for file in [empty, garbage] {
        let mut env = t.env.clone();
        env.insert("DAEDALUS_CONTROLLER_STORE", file.display().to_string());
        *STORE.lock().unwrap() = None;
        ENV.scope(env, async {
            assert_eq!(ready().await, Err(()));
            assert!(list().await.is_err());
            for token in [live.as_str(), "dmcp_gateway"] {
                assert!(authenticate("/mcp", &headers(&format!("Bearer {token}")))
                    .await
                    .is_err_and(|r| r.status() == StatusCode::SERVICE_UNAVAILABLE));
            }
        })
        .await;
    }
    *STORE.lock().unwrap() = None;
    // Node's 401, byte for byte.
    let r = Refusal::Unauthorized.response();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        r.headers()[header::WWW_AUTHENTICATE],
        "Bearer realm=\"daedalus\""
    );
    let body = r.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], UNAUTHORIZED.as_bytes());
}
