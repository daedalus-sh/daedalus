//! The reader against Node, on the same recorded upstream replies.
//!
//! `fixtures/feeds.json` was written by `fixtures/feeds.sh` (gone with Node's
//! readers in 6.2.4: `git show f0a0ee2c:agent/edge/src/feed/fixtures/feeds.sh`
//! and `feeds.mts`), and is frozen: for each case, the replies every upstream
//! gave, the request the controller sends for it (built from the same local
//! reads Node made), and Node's value, as `JSON.stringify` wrote it. The
//! reader must answer those bytes exactly, having asked the same URLs.
use super::*;
use daedalus_queries::release::wire::{NixosQuery, NotesQuery};
use serde::Deserialize;
use std::sync::Mutex as StdMutex;

const FIXTURE: &str = include_str!("../fixtures/feeds.json");
/// The fixture's fixed clock, `2026-11-16T09:30:00.000Z`.
const NOW: u64 = 1_794_821_400;

#[derive(Deserialize, Clone)]
struct Recording {
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    body: String,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    op: String,
    upstream: BTreeMap<String, Recording>,
    divergence: Option<String>,
    query: Option<serde_json::Value>,
    asked: Vec<String>,
    value: Option<String>,
}

/// Node asks GitHub for one page of sixty; the reader asks pages of the
/// binding's size. The same rows, cut where the reader cuts them.
fn node_url(url: &str) -> (String, Option<(usize, usize)>) {
    for list in ["releases", "tags"] {
        if let Some((base, query)) = url.split_once(&format!("/{list}?per_page=")) {
            if let Some((size, page)) = query.split_once("&page=") {
                let (size, page): (usize, usize) = (size.parse().unwrap(), page.parse().unwrap());
                return (
                    format!("{base}/{list}?per_page=60"),
                    Some((size * (page - 1), size)),
                );
            }
        }
    }
    (url.to_owned(), None)
}

/// Replies by URL, through the same status classification as the real
/// client; anything not recorded is a network failure.
struct Recorded {
    replies: BTreeMap<String, Recording>,
    asked: StdMutex<Vec<String>>,
}
impl Net for Recorded {
    fn fetch(&self, url: &str, _timeout: Duration) -> Result<Fetched, Failure> {
        let (key, window) = node_url(url);
        self.asked.lock().unwrap().push(key.clone());
        let reply = self.replies.get(&key).ok_or(Failure::Unavailable)?;
        let header = |name: &str| reply.headers.get(name).and_then(|v| v.parse().ok());
        super::super::classify(
            reply.status,
            header("retry-after"),
            header("x-ratelimit-remaining"),
            header("x-ratelimit-reset"),
            NOW,
        )?;
        let mut body = reply.body.clone().into_bytes();
        if let (Some((from, size)), Ok(serde_json::Value::Array(rows))) =
            (window, serde_json::from_slice::<serde_json::Value>(&body))
        {
            let rows: Vec<_> = rows.into_iter().skip(from).take(size).collect();
            body = serde_json::to_vec(&rows).unwrap();
        }
        Ok(Fetched {
            body,
            more: false,
            backoff: None,
            moved: false,
        })
    }
}

fn reader(replies: BTreeMap<String, Recording>) -> (Live, Arc<Recorded>) {
    let net = Arc::new(Recorded {
        replies,
        asked: StdMutex::new(vec![]),
    });
    struct Shared(Arc<Recorded>);
    impl Net for Shared {
        fn fetch(&self, url: &str, timeout: Duration) -> Result<Fetched, Failure> {
            self.0.fetch(url, timeout)
        }
    }
    let live = Live::new(
        Box::new(Shared(net.clone())),
        Box::new(|| NOW),
        Box::new(|| chrono::DateTime::from_timestamp(NOW as i64, 0).unwrap()),
    )
    .unwrap();
    (live, net)
}

#[test]
fn answers_what_node_answers() {
    let cases: Vec<Case> = serde_json::from_str(FIXTURE).unwrap();
    let (mut notes, mut nixos) = (0, 0);
    for case in cases {
        let request = match (case.op.as_str(), case.query) {
            ("notes", Some(q)) => Request::Notes(serde_json::from_value::<NotesQuery>(q).unwrap()),
            ("nixos", Some(q)) => Request::Nixos(serde_json::from_value::<NixosQuery>(q).unwrap()),
            // The export is missing: the controller answers without a request.
            ("nixos", None) => continue,
            _ => panic!("{}: no query", case.name),
        };
        let (live, net) = reader(case.upstream);
        let reply = live
            .answer(&serde_json::to_vec(&request).unwrap())
            .map(|bytes| String::from_utf8(bytes).unwrap());
        match case.divergence.as_deref() {
            // Node reads a repository from the image's source label; the
            // reader never does, and the row has no notes.
            Some("label") => {
                let Request::Notes(q) = &request else {
                    panic!()
                };
                assert_eq!(
                    reply.as_deref(),
                    Some(
                        format!(
                            r#"{{"container":"{}","gap":null,"build":null,"repo":null}}"#,
                            q.container
                        )
                        .as_str()
                    ),
                    "{}",
                    case.name
                );
                assert!(net.asked.lock().unwrap().is_empty());
                continue;
            }
            Some(other) => panic!("{}: unknown divergence {other}", case.name),
            None => {}
        }
        assert_eq!(reply, case.value, "{}", case.name);
        let mut asked = net.asked.lock().unwrap().clone();
        let mut expected = case.asked.clone();
        for list in [&mut asked, &mut expected] {
            list.sort();
            list.dedup();
        }
        assert_eq!(asked, expected, "{}: requests", case.name);
        match request {
            Request::Notes(_) => notes += 1,
            Request::Nixos(_) => nixos += 1,
            Request::Vendor(_)
            | Request::Gap(_)
            | Request::Installer(_)
            | Request::Actions
            | Request::Runners
            | Request::Tools
            | Request::Player(_) => {
                unreachable!("not in feeds.json")
            }
        }
    }
    assert!(notes >= 25 && nixos >= 8, "{notes} notes, {nixos} nixos");
}

#[test]
fn a_quota_pauses_the_provider_and_the_last_answer_is_served() {
    let cases: Vec<Case> = serde_json::from_str(FIXTURE).unwrap();
    let case = cases.iter().find(|c| c.name == "release list").unwrap();
    let query: NotesQuery = serde_json::from_value(case.query.clone().unwrap()).unwrap();
    let request = serde_json::to_vec(&Request::Notes(query)).unwrap();
    let clock = Arc::new(std::sync::atomic::AtomicU64::new(NOW));
    let mut replies = case.upstream.clone();
    let net = Arc::new(Recorded {
        replies: replies.clone(),
        asked: StdMutex::new(vec![]),
    });
    struct Shared(Arc<StdMutex<Arc<Recorded>>>);
    impl Net for Shared {
        fn fetch(&self, url: &str, timeout: Duration) -> Result<Fetched, Failure> {
            let net = self.0.lock().unwrap().clone();
            net.fetch(url, timeout)
        }
    }
    let current = Arc::new(StdMutex::new(net));
    let tick = clock.clone();
    let live = Live::new(
        Box::new(Shared(current.clone())),
        Box::new(move || tick.load(std::sync::atomic::Ordering::SeqCst)),
        Box::new(|| chrono::DateTime::from_timestamp(NOW as i64, 0).unwrap()),
    )
    .unwrap();
    let fresh = live.answer(&request);
    assert_eq!(
        fresh.as_deref().map(|b| std::str::from_utf8(b).unwrap()),
        case.value.as_deref()
    );
    // Past the TTL GitHub refuses: the last good answer is served, and the
    // provider is paused rather than asked again on the next read.
    for reply in replies.values_mut() {
        *reply = Recording {
            status: 403,
            headers: BTreeMap::from([
                ("x-ratelimit-remaining".into(), "0".into()),
                ("x-ratelimit-reset".into(), (NOW + 2 * FEED_TTL).to_string()),
            ]),
            body: String::new(),
        };
    }
    let refusing = Arc::new(Recorded {
        replies,
        asked: StdMutex::new(vec![]),
    });
    *current.lock().unwrap() = refusing.clone();
    clock.store(NOW + FEED_TTL, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(live.answer(&request), fresh);
    assert_eq!(refusing.asked.lock().unwrap().len(), 1);
    clock.store(
        NOW + FEED_TTL + FEED_RETRY,
        std::sync::atomic::Ordering::SeqCst,
    );
    assert_eq!(live.answer(&request), fresh);
    assert_eq!(refusing.asked.lock().unwrap().len(), 1, "paused");
    // A day on, nothing old is served: the row says GitHub did not answer.
    clock.store(
        NOW + STALE + FEED_TTL + 1,
        std::sync::atomic::Ordering::SeqCst,
    );
    let stale = String::from_utf8(live.answer(&request).unwrap()).unwrap();
    assert!(stale.contains("GitHub did not answer"), "{stale}");
}

#[test]
fn only_fixed_hosts() {
    assert_eq!(
        Provider::of("https://api.github.com/repos/a/b"),
        Some(Provider::GitHub)
    );
    assert_eq!(Provider::of("https://api.github.com.example/x"), None);
    assert_eq!(Provider::of("https://api.github.com"), None);
    assert_eq!(Provider::of("http://endoflife.date/api/nixos.json"), None);
    assert_eq!(
        Provider::of("https://raw.githubusercontent.com/x"),
        Some(Provider::Raw)
    );
}

#[test]
fn requests_are_bounded_and_closed() {
    let (live, net) = reader(BTreeMap::new());
    assert_eq!(live.answer(&vec![b' '; MAX_REQUEST + 1]), None);
    assert_eq!(live.answer(br#"{"op":"notes","container":"x","version":null,"revision":null,"manual":null,"url":"https://example.org"}"#), None);
    assert_eq!(
        live.answer(br#"{"op":"fetch","url":"https://example.org"}"#),
        None
    );
    // An unregistered explicit upstream is refused, not fetched.
    assert_eq!(
        live.answer(br#"{"op":"notes","container":"x","version":"1.0.0","revision":null,"manual":{"upstream":"someone/else","branch":null,"containers":[],"version":"1.0.0"}}"#),
        None
    );
    // A revision that is not one path segment is never put in a URL.
    let reply = live
        .answer(br#"{"op":"notes","container":"searxng","version":null,"revision":"../../x","manual":null}"#)
        .unwrap();
    assert!(String::from_utf8(reply)
        .unwrap()
        .contains("GitHub would not answer"));
    assert!(net.asked.lock().unwrap().is_empty());
}

/// `Gap` answers `versionGap` as the notes of the same container do: every
/// recorded case whose container is a plain release binding (no manual pin,
/// no branch) and that Node answered with a version gap, asked by binding.
#[test]
fn a_gap_by_binding_is_the_gap_of_its_notes() {
    use daedalus_queries::release::wire::{GapQuery, UpdateNotes};
    let cases: Vec<Case> = serde_json::from_str(FIXTURE).unwrap();
    let mut compared = 0;
    for case in cases {
        let (Some(query), Some(value)) = (case.query.clone(), case.value.clone()) else {
            continue;
        };
        if case.op != "notes" || case.divergence.is_some() {
            continue;
        }
        let q: NotesQuery = serde_json::from_value(query).unwrap();
        let notes: UpdateNotes = serde_json::from_str(&value).unwrap();
        let (None, Some(gap)) = (&q.manual, notes.gap) else {
            continue;
        };
        if q.version.is_none() {
            // The channel note is the notes' own reading of a pin with no version.
            continue;
        }
        let (live, _) = reader(case.upstream);
        let request = Request::Gap(GapQuery {
            binding: q.container.clone(),
            running: q.version.clone(),
        });
        let reply = live
            .answer(&serde_json::to_vec(&request).unwrap())
            .unwrap_or_else(|| panic!("{}: no gap", case.name));
        assert_eq!(
            serde_json::from_slice::<daedalus_queries::release::wire::VersionGap>(&reply).unwrap(),
            gap,
            "{}",
            case.name
        );
        compared += 1;
    }
    assert!(compared >= 10, "{compared} gaps compared");
    // A binding the catalog does not hold is refused, unasked.
    let (live, net) = reader(BTreeMap::new());
    let request = Request::Gap(GapQuery {
        binding: "no-such-binding".into(),
        running: Some("1.0".into()),
    });
    assert!(live
        .answer(&serde_json::to_vec(&request).unwrap())
        .is_none());
    assert!(net.asked.lock().unwrap().is_empty());
}
