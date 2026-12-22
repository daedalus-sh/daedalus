//! The gate over a real store file, started as a new site starts it.
use super::*;
use daedalus_store::ownership::enrollment;
use std::{collections::HashMap, os::unix::fs::DirBuilderExt};

const EPOCH_VALUE: &str = "e1";
const FENCE: Fence = Fence {
    family: FAMILY,
    epoch: EPOCH_VALUE,
    executor: Executor::Rust,
    generation: 1,
};
/// The same family recorded as another executor's.
const OTHER: Fence = Fence {
    executor: Executor::Legacy,
    ..FENCE
};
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
fn headers(value: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(header::AUTHORIZATION, value.parse().unwrap());
    h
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
/// A new site's store holding `rows`, or one another executor owns, and the
/// gateway's file.
fn tree(rows: Vec<Token>, ours: bool) -> Tree {
    let dir = std::env::temp_dir().join(crate::util::mint_id());
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("store.sqlite");
    let mut store = Store::open(&file).unwrap();
    let witness = dir.join("witness");
    let seal = || witness::seal(&witness, []).map(drop);
    if ours {
        let enrollment = dir.join("enrollment");
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&enrollment)
            .unwrap();
        let family = Fence {
            family: enrollment::FAMILY,
            ..FENCE
        };
        store
            .found_site(&enrollment, family, "machines", EPOCH_VALUE, seal)
            .unwrap();
        for mut row in rows {
            let revoked = row.revoked_at.take();
            store.mcp_mint(FENCE, &row).unwrap();
            if let Some(at) = revoked {
                witness::add(&witness, &row.id).unwrap();
                assert!(store.mcp_revoke(FENCE, &row.id, at).unwrap());
            }
        }
    } else {
        store.enroll_family(OTHER).unwrap();
        seal().unwrap();
    }
    std::fs::write(dir.join("gateway.env"), "MCP_GATEWAY_TOKEN=dmcp_gateway\n").unwrap();
    let env = HashMap::from([
        (EPOCH, EPOCH_VALUE.to_owned()),
        ("DAEDALUS_CONTROLLER_STORE", file.display().to_string()),
        (WITNESS, witness.display().to_string()),
        (GATEWAY, dir.join("gateway.env").display().to_string()),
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

/// `f` on a site whose tokens Rust owns, for the tests of the whole door.
pub(in crate::service::web) async fn on_an_owned_site<T>(f: impl Future<Output = T>) -> T {
    let _one = SERIAL.lock().await;
    scoped(&tree(vec![], true), f).await
}

#[test]
fn a_bearer_reads_as_the_regex_and_trim_read_it() {
    assert_eq!(bearer(&headers("Bearer dmcp_x")).as_deref(), Some("dmcp_x"));
    assert_eq!(
        bearer(&headers("bearer   dmcp_x  ")).as_deref(),
        Some("dmcp_x")
    );
    assert_eq!(
        bearer(&headers("BEARER\tdmcp_x")).as_deref(),
        Some("dmcp_x")
    );
    for refused in [
        "Bearer",
        "Bearer ",
        "Bearerdmcp_x",
        "Basic dmcp_x",
        "Bearer ddevice_x",
        "Bearer    ",
    ] {
        assert_eq!(bearer(&headers(refused)), None, "{refused:?}");
    }
    let mut two = headers("Bearer a");
    two.append(header::AUTHORIZATION, "Bearer b".parse().unwrap());
    assert_eq!(bearer(&two), None);
    assert_eq!(bearer(&HeaderMap::new()), None);

    let who = Who {
        id: "gateway".into(),
        label: "gateway".into(),
        scope: "write",
    };
    assert_eq!(who.actor().as_deref(), Some("mcp:gateway"));
    // sha256('["mcp","gateway","write"]'), as diagnostics.ts writes it.
    assert_eq!(
        who.principal(),
        hex::encode(Sha256::digest(br#"["mcp","gateway","write"]"#))
    );
    let read = Who {
        id: "x".into(),
        label: " a ".into(),
        scope: "read",
    };
    assert_eq!(read.actor(), None);
}

#[tokio::test]
async fn the_store_authenticates_and_the_witness_outlives_a_restore() {
    let _one = SERIAL.lock().await;
    let (live, live_row) = token(1, "write", false);
    let (read, read_row) = token(2, "read", false);
    let (gone, gone_row) = token(3, "write", true);
    let t = tree(vec![live_row, read_row, gone_row], true);
    scoped(&t, async {
        assert_eq!(door().await, Ok(Door::Rust));
        let who = identify(&headers(&format!("Bearer {live}")), Door::Rust)
            .await
            .ok()
            .unwrap();
        assert_eq!(
            (who.scope, who.actor().as_deref()),
            ("write", Some("mcp:label 1"))
        );
        let who = identify(&headers(&format!("Bearer {read}")), Door::Rust)
            .await
            .ok()
            .unwrap();
        assert_eq!(who.actor(), None);
        assert_eq!(
            identify(&headers(&format!("Bearer {gone}")), Door::Rust)
                .await
                .err(),
            Some(Refusal::Unauthorized)
        );
        assert_eq!(
            identify(&headers("Bearer dmcp_unknown"), Door::Rust)
                .await
                .err(),
            Some(Refusal::Unauthorized)
        );
        let gw = identify(&headers("Bearer dmcp_gateway"), Door::Rust)
            .await
            .ok()
            .unwrap();
        assert_eq!(gw.id, "gateway");

        // Mint, list, revoke through Settings' three.
        let (fresh, fresh_row) = token(4, "read", false);
        let id = fresh_row.id.clone();
        assert_eq!(mint(fresh_row).await, Ok(Some(())));
        let rows = list().await.unwrap().unwrap();
        assert_eq!(
            rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>()[0],
            id,
            "newest first"
        );
        assert!(identify(&headers(&format!("Bearer {fresh}")), Door::Rust)
            .await
            .is_ok());
        assert_eq!(
            revoke("00000000-0000-4000-8000-000000000099".into(), 9).await,
            Ok(Some(false))
        );
        assert_eq!(revoke(id.clone(), 9).await, Ok(Some(true)));
        assert_eq!(
            identify(&headers(&format!("Bearer {fresh}")), Door::Rust)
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
                scope: "read"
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
    let t2 = tree(vec![again_row], true);
    let mut env = t2.env.clone();
    env.insert(WITNESS, witness_path.display().to_string());
    let t2 = Tree {
        dir: t2.dir.clone(),
        env,
    };
    scoped(&t2, async {
        assert_eq!(
            identify(&headers(&format!("Bearer {again}")), Door::Rust)
                .await
                .err(),
            Some(Refusal::Unauthorized)
        );
        // No witness at all: fail closed.
        let mut env = t2.env.clone();
        env.insert(WITNESS, t2.dir.join("absent").display().to_string());
        let out = ENV
            .scope(
                env,
                identify(&headers(&format!("Bearer {again}")), Door::Rust),
            )
            .await;
        assert_eq!(out.err(), Some(Refusal::Unavailable));
    })
    .await;
}

#[tokio::test]
async fn without_a_family_or_while_it_is_paused_no_token_passes() {
    let _one = SERIAL.lock().await;
    let (live, _) = token(1, "write", false);
    // A family that is not the controller's: nobody, not even the gateway.
    let t = tree(vec![], false);
    scoped(&t, async {
        assert_eq!(door().await, Err(()));
        assert!(list().await.is_err());
        for token in [live.as_str(), "dmcp_gateway"] {
            assert!(authenticate(&headers(&format!("Bearer {token}")))
                .await
                .is_err_and(|r| r.status() == StatusCode::SERVICE_UNAVAILABLE));
        }
    })
    .await;
    // Paused: table tokens wait, the gateway passes.
    {
        let mut store = Store::open(&t.dir.join("store.sqlite")).unwrap();
        store.pause(OTHER).unwrap();
    }
    scoped(&t, async {
        assert_eq!(door().await, Ok(Door::Paused));
        assert_eq!(
            identify(&headers(&format!("Bearer {live}")), Door::Paused)
                .await
                .err(),
            Some(Refusal::Unavailable)
        );
        assert!(identify(&headers("Bearer dmcp_gateway"), Door::Paused)
            .await
            .is_ok());
    })
    .await;
    // No epoch named: refused, without opening anything.
    let mut env = t.env.clone();
    env.remove(EPOCH);
    assert_eq!(ENV.scope(env, door()).await, Err(()));
    // A store that never had the family.
    let mut env = t.env.clone();
    let empty = t.dir.join("empty.sqlite");
    drop(Store::open(&empty).unwrap());
    env.insert("DAEDALUS_CONTROLLER_STORE", empty.display().to_string());
    *STORE.lock().unwrap() = None;
    assert_eq!(ENV.scope(env, door()).await, Err(()));
    // An epoch the store was not enrolled under: fail closed.
    let mut env = t.env.clone();
    env.insert(EPOCH, "other".into());
    *STORE.lock().unwrap() = None;
    assert_eq!(ENV.scope(env, door()).await, Err(()));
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
