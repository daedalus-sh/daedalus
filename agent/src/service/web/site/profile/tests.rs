use super::*;
use serde_json::json;
use std::path::PathBuf;
#[cfg(unix)]
use tokio::net::UnixListener;

tokio::task_local! {
    /// The services reader a test stands up, in place of the host's.
    pub(super) static SOCKET: Option<PathBuf>;
}

/// A save empties the whole account cache, as the app's does, so the tests that
/// read through it take turns.
static CACHE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn text(r: Reply) -> String {
    r.unwrap().get().to_owned()
}

/// A scratch dir with a publishing export naming Pocket ID, and a site
/// export naming the operator.
fn export(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("profile-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("publishing.json"),
        json!({"webApps": {"pocket-id": {"hostname": "id.example.org"}}}).to_string(),
    )
    .unwrap();
    dir
}
fn ctx(export: Option<PathBuf>) -> Context {
    Context {
        export,
        zoneinfo: "/etc/zoneinfo".into(),
        labels: None,
        feeds: None,
        bridge_status: None,
        matrix_status: None,
    }
}

/// A stand-in services reader: answers each request with the next reply
/// and hands back every request it took.
#[cfg(unix)]
async fn reader(
    dir: &Path,
    replies: Vec<account::Reply>,
) -> (
    PathBuf,
    tokio::sync::mpsc::UnboundedReceiver<account::Request>,
) {
    let socket = dir.join("services.sock");
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        for reply in replies {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut frame = [0; 16];
            client.read_exact(&mut frame).await.unwrap();
            let op = Op::decode(frame).unwrap();
            let mut len = [0; 4];
            client.read_exact(&mut len).await.unwrap();
            let mut payload = vec![0; u32::from_be_bytes(len) as usize];
            client.read_exact(&mut payload).await.unwrap();
            tx.send(account::Request::decode(op, &payload).unwrap())
                .unwrap();
            client.write_all(&reply.encode()).await.unwrap();
        }
    });
    (socket, rx)
}
#[cfg(unix)]
fn answered(status: u16, body: Value) -> account::Reply {
    account::Reply::Answered {
        status,
        body: body.to_string().into_bytes(),
    }
}
async fn run<F: std::future::Future<Output = Reply>>(
    socket: Option<PathBuf>,
    who: Who,
    f: F,
) -> Reply {
    SOCKET.scope(socket, WHO.scope(who, f)).await
}

#[cfg(unix)]
fn user(id: &str) -> Value {
    json!({
        "id": id, "username": "ana", "email": "ana@example.org", "emailVerified": true,
        "firstName": "Ana", "lastName": "Lima", "displayName": "", "isAdmin": true,
        "locale": null, "disabled": false, "ldapId": null,
        "userGroups": [{"name": "zeta"}, {"name": "admins", "friendlyName": "Admins"}, {"name": ""}],
    })
}

#[tokio::test]
async fn nobody_and_an_unlinked_person_are_told_so_and_pocket_id_is_never_asked() {
    let _turn = CACHE.lock().await;
    let dir = export("unlinked");
    let c = ctx(Some(dir.clone()));
    // No reader at all: nothing here may need one.
    for (who, reason) in [(Who::Nobody, NO_SESSION), (Who::Unlinked, NOT_LINKED)] {
        assert_eq!(
            text(run(None, who.clone(), profile_entry(&c, Value::Null)).await),
            json!({"ok": false, "reason": reason}).to_string()
        );
        assert_eq!(
            text(run(None, who.clone(), account_entry(&c, Value::Null)).await),
            "null"
        );
        for write in [
            save_profile_entry(&c, json!({"firstName": "A"})),
            reset_profile_picture_entry(&c, Value::Null),
            upload_profile_picture_entry(&c, json!({"contentType": "image/png", "base64": "AAAA"})),
        ] {
            assert_eq!(
                run(None, who.clone(), write).await.unwrap_err(),
                OpError::Failed
            );
        }
    }
    // A store that could not say is the app's 500, never someone's account.
    assert_eq!(
        run(None, Who::Unknown, profile_entry(&c, Value::Null))
            .await
            .unwrap_err(),
        OpError::Failed
    );
    // Outside any route's scope: nobody.
    assert_eq!(
        text(profile_entry(&c, Value::Null).await),
        json!({"ok": false, "reason": NO_SESSION}).to_string()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_linked_person_reads_their_account_in_the_apps_shape() {
    let _turn = CACHE.lock().await;
    let dir = export("read");
    let c = ctx(Some(dir.clone()));
    let id = "3f1c2b9e-0d4a-4c8e-9b1f-6a7d5e2c4b10";
    let (socket, mut seen) = reader(&dir, vec![answered(200, user(id))]).await;
    let who = Who::Linked(id.into());
    let read = text(
        run(
            Some(socket.clone()),
            who.clone(),
            profile_entry(&c, Value::Null),
        )
        .await,
    );
    let version = boot();
    assert_eq!(
        read,
        format!(
            r#"{{"ok":true,"value":{{"id":"{id}","username":"ana","firstName":"Ana","lastName":"Lima","displayName":"","email":"ana@example.org","emailVerified":true,"isAdmin":true,"groups":["Admins","zeta"],"managedByLdap":false,"accountUrl":"https://id.example.org/settings/account","pictureVersion":{version}}}}}"#
        )
    );
    assert_eq!(seen.recv().await.unwrap(), request(Op::Get, id));
    // The rail's button, from the minute-long cache: no second request.
    assert_eq!(
        text(run(Some(socket), who, account_entry(&c, Value::Null)).await),
        format!(
            r#"{{"name":"Ana Lima","username":"ana","email":"ana@example.org","pictureVersion":{version},"accountUrl":"https://id.example.org/settings/account"}}"#
        )
    );
    assert!(seen.try_recv().is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn pocket_id_down_or_missing_is_a_reason_on_this_page_alone() {
    let _turn = CACHE.lock().await;
    let dir = export("down");
    let c = ctx(Some(dir.clone()));
    let reason = |id: &str, replies, socket: bool| {
        let (c, dir) = (c.clone(), dir.clone());
        let id = id.to_owned();
        async move {
            let (path, _seen) = reader(&dir, replies).await;
            text(
                run(
                    socket.then_some(path),
                    Who::Linked(id),
                    profile_entry(&c, Value::Null),
                )
                .await,
            )
        }
    };
    let not_ok = |r: &str| json!({"ok": false, "reason": r}).to_string();
    assert_eq!(
        reason("down-1", vec![account::Reply::Silent], true).await,
        not_ok(SILENT)
    );
    assert_eq!(
        reason("down-2", vec![account::Reply::NoKey], true).await,
        not_ok(NO_KEY)
    );
    assert_eq!(reason("down-3", vec![], false).await, not_ok(NO_KEY));
    assert_eq!(
        reason("down-4", vec![answered(404, json!({}))], true).await,
        not_ok(NO_ACCOUNT)
    );
    assert_eq!(
        reason(
            "down-5",
            vec![answered(403, json!({"detail": "forbidden key"}))],
            true
        )
        .await,
        not_ok("Pocket ID: forbidden key")
    );
    assert_eq!(
        reason("down-6", vec![answered(502, json!("x"))], true).await,
        not_ok("Pocket ID answered HTTP 502.")
    );
    assert_eq!(
        text(
            run(
                None,
                Who::Linked("down-7".into()),
                account_entry(&c, Value::Null)
            )
            .await
        ),
        "null"
    );
    // Not published: said before anything is dialled.
    assert_eq!(
        text(
            run(
                None,
                Who::Linked("down-8".into()),
                profile_entry(&ctx(None), Value::Null)
            )
            .await
        ),
        not_ok(NOT_PUBLISHED)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_save_resends_the_three_booleans_as_read_and_reads_back() {
    let _turn = CACHE.lock().await;
    let dir = export("save");
    let c = ctx(Some(dir.clone()));
    let id = "save-account";
    let mut after = user(id);
    after["firstName"] = json!("Anna");
    let (socket, mut seen) = reader(
        &dir,
        vec![
            answered(200, user(id)),
            answered(200, json!({})),
            answered(200, after),
        ],
    )
    .await;
    let read = text(
        run(
            Some(socket),
            Who::Linked(id.into()),
            save_profile_entry(&c, json!({"firstName": "  Anna "})),
        )
        .await,
    );
    assert!(
        read.starts_with(
            r#"{"ok":true,"value":{"id":"save-account","username":"ana","firstName":"Anna""#
        ),
        "{read}"
    );
    assert_eq!(seen.recv().await.unwrap().op, Op::Get);
    let put = seen.recv().await.unwrap();
    assert_eq!(put.op, Op::Save);
    assert_eq!(
        String::from_utf8(put.body).unwrap(),
        r#"{"username":"ana","email":"ana@example.org","firstName":"Anna","lastName":"Lima","displayName":"","locale":null,"isAdmin":true,"disabled":false,"emailVerified":true}"#
    );
    assert_eq!(seen.recv().await.unwrap().op, Op::Get, "read fresh after");
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_save_is_refused_before_it_could_reset_a_flag_or_touch_ldap() {
    let _turn = CACHE.lock().await;
    let dir = export("refused");
    let c = ctx(Some(dir.clone()));
    let mut no_flag = user("no-flag");
    no_flag.as_object_mut().unwrap().remove("disabled");
    let mut ldap = user("ldap");
    ldap["ldapId"] = json!("cn=ana");
    for (id, account) in [("no-flag", no_flag), ("ldap", ldap)] {
        let (socket, mut seen) = reader(&dir, vec![answered(200, account)]).await;
        let saved = run(
            Some(socket),
            Who::Linked(id.into()),
            save_profile_entry(&c, json!({"lastName": "X"})),
        )
        .await;
        assert_eq!(saved.unwrap_err(), OpError::Failed, "{id}");
        assert_eq!(seen.recv().await.unwrap().op, Op::Get);
        assert!(seen.recv().await.is_none(), "{id}: no PUT");
    }
    // A write Pocket ID did not acknowledge is the app's 500, sent once.
    let (socket, mut seen) = reader(
        &dir,
        vec![answered(200, user("lost")), account::Reply::Silent],
    )
    .await;
    let saved = run(
        Some(socket),
        Who::Linked("lost".into()),
        save_profile_entry(&c, json!({"lastName": "X"})),
    )
    .await;
    assert_eq!(saved.unwrap_err(), OpError::Failed);
    assert_eq!(seen.recv().await.unwrap().op, Op::Get);
    assert_eq!(seen.recv().await.unwrap().op, Op::Save);
    assert!(seen.recv().await.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_patch_is_checked_as_the_app_checks_it() {
    assert!(
        patch_of(json!([])).unwrap().is_empty(),
        "an empty array is an empty patch"
    );
    for bad in [
        json!(null),
        json!("x"),
        json!(["a"]),
        json!({"isAdmin": "true"}),
        json!({"email": 1}),
    ] {
        assert_eq!(
            patch_of(bad.clone()).unwrap_err(),
            OpError::Invalid,
            "{bad}"
        );
    }
    let fits = |v: Value| patch_fits(&patch_of(v).unwrap());
    assert!(fits(
        json!({"username": " ana ", "email": "a@b", "displayName": "x".repeat(100)})
    ));
    for bad in [
        json!({"username": "  "}),
        json!({"username": "a b"}),
        json!({"username": "a".repeat(51)}),
        json!({"firstName": "a".repeat(51)}),
        json!({"displayName": "a".repeat(101)}),
        json!({"email": "@b"}),
        json!({"email": "a@"}),
        json!({"email": "a @b"}),
        json!({"email": ""}),
    ] {
        assert!(!fits(bad.clone()), "{bad}");
    }
    // JavaScript's trim and \s: U+FEFF is space, U+0085 is not.
    assert_eq!(js_trim("\u{feff} a \u{a0}"), "a");
    assert_eq!(js_trim("\u{85}a"), "\u{85}a");
}

#[tokio::test]
async fn a_picture_is_png_or_jpeg_base64_of_at_most_5_mb() {
    let c = ctx(None);
    for bad in [
        json!({"contentType": "image/gif", "base64": "AAAA"}),
        json!({"contentType": "image/png", "base64": "AA AA"}),
        json!({"contentType": "image/png", "base64": "AA==="}),
        json!({"contentType": "image/png"}),
    ] {
        assert_eq!(
            run(
                None,
                Who::Unlinked,
                upload_profile_picture_entry(&c, bad.clone())
            )
            .await
            .unwrap_err(),
            OpError::Invalid,
            "{bad}"
        );
    }
    assert!(base64_shape("AAAA") && base64_shape("AAA=") && !base64_shape("="));
    assert_eq!(base64_bytes("AAAA").unwrap(), [0, 0, 0]);
    assert_eq!(base64_bytes("AAA").unwrap(), [0, 0], "padding optional");
    assert_eq!(
        base64_bytes("AAAAB").unwrap(),
        [0, 0, 0],
        "a dangling char dropped"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_picture_upload_and_reset_go_to_the_linked_account_and_bump_its_version() {
    let _turn = CACHE.lock().await;
    let dir = export("picture");
    let c = ctx(Some(dir.clone()));
    let id = "picture-account";
    let (socket, mut seen) = reader(
        &dir,
        vec![
            answered(200, user(id)),
            answered(200, json!({})),
            answered(204, json!(null)),
        ],
    )
    .await;
    let who = Who::Linked(id.into());
    let up = run(
        Some(socket.clone()),
        who.clone(),
        upload_profile_picture_entry(
            &c,
            json!({"contentType": "image/jpeg", "base64": "/9j/AA=="}),
        ),
    )
    .await;
    assert_eq!(text(up), r#"{"ok":true}"#);
    assert_eq!(seen.recv().await.unwrap().op, Op::Get);
    let put = seen.recv().await.unwrap();
    assert_eq!(
        (put.op, put.id.as_str(), put.content_type, put.body),
        (
            Op::PictureSave,
            id,
            Some("image/jpeg"),
            vec![0xff, 0xd8, 0xff, 0]
        )
    );
    let bumped = caches().picture_changed_at.get(id).copied().unwrap();
    assert!(bumped >= boot());
    let reset = run(
        Some(socket),
        who,
        reset_profile_picture_entry(&c, Value::Null),
    )
    .await;
    assert_eq!(text(reset), r#"{"ok":true}"#);
    let del = seen.recv().await.unwrap();
    assert_eq!((del.op, del.id.as_str()), (Op::PictureReset, id));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn the_operator_is_the_identity_exports_or_blank() {
    let dir = export("operator");
    let c = ctx(Some(dir.clone()));
    assert_eq!(
        text(operator_entry(&c, Value::Null).await),
        r#"{"user":"","group":""}"#
    );
    std::fs::write(
        dir.join("site.json"),
        json!({
            "hostname": "h", "baseDomain": "example.org", "wanHost": "w", "lanIp": "10.0.0.2",
            "stateRoot": "/s", "timezone": "UTC", "owner": "o", "registryUrl": "r", "grafanaUrl": "g",
            "nixos": {"version": "26.11", "release": "26.11", "codeName": "x", "revision": null,
                      "kernel": "6", "stateVersion": "25.11"},
            "network": {"interface": null, "gateway": null},
            "operator": {"user": "santa", "group": "users", "uid": 1000},
            "mail": {"sender": "", "alertTo": "", "smtpHost": "", "smtpPort": null},
            "controlPlane": {"label": null, "previousLabel": null, "hostname": null, "aliases": []},
            "git": {"box": {"name": "", "email": ""}, "operator": {"name": "", "email": ""}},
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        text(operator_entry(&c, Value::Null).await),
        r#"{"user":"santa","group":"users"}"#
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
async fn picture(
    c: &Context,
    socket: Option<PathBuf>,
    who: Who,
) -> (u16, Vec<(String, String)>, Vec<u8>) {
    use http_body_util::BodyExt;
    let r = SOCKET.scope(socket, profile_picture(c, &who)).await;
    let status = r.status().as_u16();
    let headers = r
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_owned()))
        .collect();
    let body = r.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, body)
}

#[cfg(unix)]
#[tokio::test]
async fn the_picture_is_the_linked_accounts_or_a_bare_404() {
    let _turn = CACHE.lock().await;
    let dir = export("picture-get");
    let c = ctx(Some(dir.clone()));
    // Nobody, unlinked, unknown: a plain 404, and Pocket ID is never asked.
    for who in [Who::Nobody, Who::Unlinked, Who::Unknown] {
        assert_eq!(picture(&c, None, who).await, (404, vec![], vec![]));
    }
    let id = "picture-get-account";
    let (socket, mut seen) = reader(
        &dir,
        vec![
            answered(200, user(id)),
            account::Reply::Answered {
                status: 200,
                body: b"image/jpeg\nJPEGBYTES".to_vec(),
            },
        ],
    )
    .await;
    let who = Who::Linked(id.into());
    let shown = (
        200,
        vec![
            ("content-type".to_owned(), "image/jpeg".to_owned()),
            (
                "cache-control".to_owned(),
                "private, max-age=300".to_owned(),
            ),
            ("x-content-type-options".to_owned(), "nosniff".to_owned()),
        ],
        b"JPEGBYTES".to_vec(),
    );
    assert_eq!(picture(&c, Some(socket.clone()), who.clone()).await, shown);
    assert_eq!(seen.recv().await.unwrap().op, Op::Get);
    let asked = seen.recv().await.unwrap();
    assert_eq!((asked.op, asked.id.as_str()), (Op::Picture, id));
    // Again within five minutes: the same bytes, and nothing asked.
    assert_eq!(picture(&c, Some(socket.clone()), who.clone()).await, shown);
    assert!(seen.try_recv().is_err());
    // A change through here drops the copy.
    picture_changed(id);
    assert!(!caches().pictures.contains_key(id));
    std::fs::remove_dir_all(dir).unwrap();

    // No content type from Pocket ID is a PNG; its refusal is a 404.
    let dir = export("picture-kinds");
    let c = ctx(Some(dir.clone()));
    let (untyped, missing) = ("picture-untyped", "picture-missing");
    let (socket, _seen) = reader(
        &dir,
        vec![
            answered(200, user(untyped)),
            account::Reply::Answered {
                status: 200,
                body: b"\nPNG".to_vec(),
            },
            answered(200, user(missing)),
            answered(404, json!({"error": "not found"})),
        ],
    )
    .await;
    let (status, headers, body) =
        picture(&c, Some(socket.clone()), Who::Linked(untyped.into())).await;
    assert_eq!(
        (status, &headers[0].1, body),
        (200, &"image/png".to_owned(), b"PNG".to_vec())
    );
    assert_eq!(
        picture(&c, Some(socket), Who::Linked(missing.into())).await,
        (404, vec![], vec![])
    );
    std::fs::remove_dir_all(dir).unwrap();
}
