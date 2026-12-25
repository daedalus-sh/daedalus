//! The reader's GitHub grant: what lifts its GitHub reads off the box's
//! anonymous 60 an hour.
//!
//! The host mints it (`nix/stacks/daedalus/host/feeds-grant.sh`): an
//! installation token of the GitHub App, `read` only, bound to one public
//! repository, an hour long, replaced every twenty minutes, published as
//! `/run/grant/feeds.json` and mounted into this container alone. The App's
//! primary token, which writes checks and deployments, never is. What the
//! reader asks GitHub is public either way; the grant buys headroom, not
//! access, so the reader holds it to the same terms the minter does and
//! drops it at the first doubt:
//!
//! - a grant naming any permission outside `ALLOWED`, or any value but
//!   `read`, is refused, as is one not bound to one public repository;
//! - an expired grant, or one GitHub answers 401 to (revoked), is not used
//!   again until the host publishes another generation;
//! - its own hourly allowance (`HOURLY`, a share of the installation's) and
//!   GitHub's quota replies pause it.
//!
//! Without a usable grant every GitHub read is anonymous, as before, and an
//! Updates row backed by GitHub says why (`UpdateNotes::anonymous`). A box
//! with no grant directory (no GitHub App) reads anonymously by design and
//! says nothing. The token is sent to `api.github.com` alone, and never
//! leaves this module but as that one header.
use super::{
    bounded,
    catalog::{Kind, GARAGE},
    Allowance, Failure, Fetched, Live, Provider,
};
use daedalus_queries::release::wire::UpdateNotes;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::Read,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const DIR: &str = "/run/grant";
const SLOT: &str = "/run/grant/feeds.json";
const MAX_FILE: usize = 8192;
const API: &str = "https://api.github.com/";
/// The permissions a grant may carry, each `read` (the minter's `ALLOWED`).
const ALLOWED: [&str; 3] = ["actions", "contents", "metadata"];
/// A grant with less left than this is treated as expired.
const MARGIN: u64 = 60;
/// Requests an hour through the grant. The installation's 5000 are shared
/// with the builder and the app; the reader takes a fifth.
pub(super) const HOURLY: u32 = 1000;
/// The longest reason from the host's file kept on a row.
const MAX_REASON: usize = 200;

/// One usable grant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Grant {
    pub(super) generation: u64,
    pub(super) token: String,
    pub(super) expires_at: u64,
}

/// What the slot holds, read at one instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    /// No grant directory: this box gives the reader none.
    Unconfigured,
    /// A directory, but no grant to use, and why.
    Refused(String),
    Ready(Grant),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    version: u32,
    state: String,
    reason: Option<String>,
    generation: u64,
    token: Option<String>,
    expires_at: Option<u64>,
    permissions: Option<BTreeMap<String, String>>,
    repository: Option<Repository>,
}
#[derive(Deserialize)]
struct Repository {
    id: u64,
    private: bool,
}

fn token_ok(token: &str) -> bool {
    (1..=4096).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The host's words, made safe for a row: no control characters, bounded.
fn reason(text: Option<&str>) -> String {
    let text: String = text
        .unwrap_or("no reason given")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_REASON)
        .collect();
    text.trim().to_owned()
}

/// The slot's bytes, judged at `now` (epoch seconds).
pub(super) fn parse(bytes: &[u8], now: u64) -> Slot {
    let refused = |why: &str| Slot::Refused(why.to_owned());
    if bytes.len() > MAX_FILE {
        return refused("the feed grant file could not be read");
    }
    let Ok(file) = serde_json::from_slice::<File>(bytes) else {
        return refused("the feed grant file could not be read");
    };
    if file.version != 1 {
        return refused("the feed grant file could not be read");
    }
    if file.state != "ok" {
        return Slot::Refused(format!(
            "the host minted no feed grant ({})",
            reason(file.reason.as_deref())
        ));
    }
    let Some(permissions) = file.permissions.filter(|p| !p.is_empty()) else {
        return refused("the feed grant names no permissions, so it was refused");
    };
    if permissions
        .iter()
        .any(|(name, level)| !ALLOWED.contains(&name.as_str()) || level != "read")
    {
        return refused("the feed grant carries more than read permissions, so it was refused");
    }
    if !file.repository.is_some_and(|r| r.id > 0 && !r.private) {
        return refused("the feed grant is not bound to one public repository, so it was refused");
    }
    let Some(token) = file.token.filter(|t| token_ok(t)) else {
        return refused("the feed grant carries no usable token");
    };
    let expires_at = file.expires_at.unwrap_or(0);
    if expires_at <= now.saturating_add(MARGIN) {
        return refused("the feed grant has expired");
    }
    Slot::Ready(Grant {
        generation: file.generation,
        token,
        expires_at,
    })
}

/// The slot on disk.
fn disk(now: u64) -> Slot {
    if !Path::new(DIR).is_dir() {
        return Slot::Unconfigured;
    }
    let mut bytes = Vec::new();
    match std::fs::File::open(SLOT) {
        Ok(file) => match file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes) {
            Ok(_) => parse(&bytes, now),
            Err(_) => Slot::Refused("the feed grant file could not be read".into()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Slot::Refused("no feed grant has been minted yet".into())
        }
        Err(_) => Slot::Refused("the feed grant file could not be read".into()),
    }
}

type Source = Box<dyn Fn(u64) -> Slot + Send + Sync>;

/// The reader's hold on the slot: where it is read from, the generation
/// GitHub last refused, and the grant's own allowance.
pub(super) struct Grants {
    source: Source,
    revoked: Mutex<Option<u64>>,
    allowance: Mutex<Allowance>,
}
impl Grants {
    pub(super) fn new(source: Source) -> Self {
        Self {
            source,
            revoked: Mutex::new(None),
            allowance: Mutex::new(Allowance::default()),
        }
    }
    pub(super) fn disk() -> Self {
        Self::new(Box::new(disk))
    }
}

/// Why a granted request did not answer.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::feed) enum Refusal {
    /// 401: GitHub no longer takes this token.
    Unauthorized,
    Failed(Failure),
}

/// One GET to `api.github.com` with the grant, on the anonymous client's
/// terms (https only, no redirect but `moved`, no proxy, a deadline, a bounded body),
/// its status read as `super::get` reads it but for a 401.
pub(super) fn get(url: &str, timeout: Duration, token: &str) -> Result<Fetched, Refusal> {
    if !url.starts_with(API) || !token_ok(token) {
        return Err(Refusal::Failed(Failure::Invalid));
    }
    let client = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .timeout(timeout)
        .redirects(0)
        .build();
    let ask = |url: &str| {
        let request = client
            .get(url)
            .set("User-Agent", "daedalus-release-reader")
            .set("Accept", "application/vnd.github+json")
            .set("Authorization", &format!("Bearer {token}"));
        match request.call() {
            Ok(r) | Err(ureq::Error::Status(_, r)) => Ok(r),
            Err(_) => Err(Refusal::Failed(Failure::Unavailable)),
        }
    };
    let mut response = ask(url)?;
    if let Some(moved) = super::super::moved(url, response.status(), response.header("Location")) {
        response = ask(&moved)?;
    }
    if response.status() == 401 {
        return Err(Refusal::Unauthorized);
    }
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Refusal::Failed(Failure::Unavailable))?
        .as_secs();
    let seconds = |key: &str| response.header(key).and_then(|v| v.parse::<u64>().ok());
    super::super::classify(
        response.status(),
        seconds("Retry-After"),
        seconds("X-RateLimit-Remaining"),
        seconds("X-RateLimit-Reset"),
        epoch,
    )
    .map_err(Refusal::Failed)?;
    let more = response
        .header("Link")
        .is_some_and(|v| v.contains("rel=\"next\""));
    let backoff = (seconds("X-RateLimit-Remaining") == Some(0)).then(|| {
        seconds("X-RateLimit-Reset")
            .unwrap_or(0)
            .saturating_sub(epoch)
            .max(60)
    });
    Ok(Fetched {
        moved: super::super::was_moved(&response),
        body: bounded(response.into_reader()).map_err(Refusal::Failed)?,
        more,
        backoff,
    })
}

impl Live {
    /// The grant to use now, if there is one GitHub has not refused.
    fn usable(&self, now: u64) -> Option<Grant> {
        let Slot::Ready(grant) = (self.grant.source)(now) else {
            return None;
        };
        let revoked = self.grant.revoked.lock().ok()?;
        (*revoked != Some(grant.generation)).then_some(grant)
    }

    /// Charges one request to the grant's allowance; `false` when it is
    /// spent or paused.
    fn charge(&self, now: u64) -> bool {
        let Ok(mut a) = self.grant.allowance.lock() else {
            return false;
        };
        if now < a.paused_until {
            return false;
        }
        if now.saturating_sub(a.window) >= 3600 {
            a.window = now;
            a.used = 0;
        }
        if a.used >= HOURLY {
            return false;
        }
        a.used += 1;
        true
    }

    fn pause(&self, now: u64, seconds: u64) {
        if let Ok(mut a) = self.grant.allowance.lock() {
            a.paused_until = a.paused_until.max(now.saturating_add(seconds));
        }
    }

    /// `url` through the grant, or `None`: no usable grant, its allowance
    /// spent, or GitHub refused it, and the caller reads anonymously. A 401
    /// marks that generation refused and tries once more, in case the host
    /// has published the next one since.
    pub(super) fn granted(&self, url: &str, deadline: Instant) -> Option<Result<Fetched, Failure>> {
        if Provider::of(url) != Some(Provider::GitHub) || !url.starts_with(API) {
            return None;
        }
        for _ in 0..2 {
            let now = (self.now)();
            let grant = self.usable(now)?;
            let timeout = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())?;
            if !self.charge(now) {
                return None;
            }
            match self.net.fetch_as(url, timeout, &grant.token) {
                Err(Refusal::Unauthorized) => {
                    if let Ok(mut revoked) = self.grant.revoked.lock() {
                        *revoked = Some(grant.generation);
                    }
                }
                Err(Refusal::Failed(Failure::Quota(seconds))) => {
                    self.pause(now, seconds);
                    return None;
                }
                Err(Refusal::Failed(failure)) => return Some(Err(failure)),
                Ok(fetched) => {
                    if let Some(seconds) = fetched.backoff {
                        self.pause(now, seconds);
                    }
                    return Some(Ok(fetched));
                }
            }
        }
        None
    }

    /// Why a GitHub read made now would go without the grant, for the row;
    /// `None` when it would use it, or when this box gives the reader none.
    pub(super) fn anonymous(&self) -> Option<String> {
        let now = (self.now)();
        let why = match (self.grant.source)(now) {
            Slot::Unconfigured => return None,
            Slot::Refused(why) => why,
            Slot::Ready(grant) => {
                let revoked = self.grant.revoked.lock().ok()?;
                let a = self.grant.allowance.lock().ok()?;
                if *revoked == Some(grant.generation) {
                    "GitHub refused the feed grant (revoked)".to_owned()
                } else if now < a.paused_until
                    || (now.saturating_sub(a.window) < 3600 && a.used >= HOURLY)
                {
                    "the feed grant's hourly allowance is spent".to_owned()
                } else {
                    return None;
                }
            }
        };
        Some(format!(
            "Read from GitHub anonymously, on your home's shared 60 requests an hour: {why}."
        ))
    }

    /// An Updates row, saying why its GitHub reads go without the grant when
    /// they do. Only a row read from GitHub: a registered source of that repo
    /// whose releases, tags or commits `api.github.com` serves. A python.org
    /// or postgresql.org binding names a GitHub repo but never reads it.
    pub(super) fn noted(&self, mut notes: UpdateNotes) -> UpdateNotes {
        let github = notes.repo.as_deref().is_some_and(|repo| {
            self.inventory
                .values()
                .chain(self.curated.values())
                .filter(|s| s.repo == repo)
                .any(|s| match s.kind {
                    Kind::Releases | Kind::Tags => {
                        s.repo != GARAGE && Provider::of(&s.page_url(1)) == Some(Provider::GitHub)
                    }
                    Kind::Python | Kind::Postgres => false,
                })
        });
        if github {
            notes.anonymous = self.anonymous();
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Method, Net, Raw};
    use super::*;
    use std::sync::{
        atomic::{AtomicU64, Ordering::SeqCst},
        Arc,
    };

    const NOW: u64 = 1_794_821_400;
    const RELEASES: &str = "https://api.github.com/repos/a/b/releases?per_page=60&page=1";

    fn file(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let mut v = serde_json::json!({
            "version": 1, "state": "ok", "reason": null, "generation": 7,
            "installation": 99, "repository": {"id": 45, "private": false},
            "permissions": {"metadata": "read", "contents": "read"},
            "token": "ghs_test", "expiresAt": NOW + 3600, "mintedAt": "x"
        });
        edit(&mut v);
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn only_a_current_read_only_public_grant_is_ready() {
        assert_eq!(
            parse(&file(|_| {}), NOW),
            Slot::Ready(Grant {
                generation: 7,
                token: "ghs_test".into(),
                expires_at: NOW + 3600
            })
        );
        let refused = |edit: fn(&mut serde_json::Value), why: &str| {
            let Slot::Refused(got) = parse(&file(edit), NOW) else {
                panic!("{why}: not refused")
            };
            assert!(got.contains(why), "{got} / {why}");
        };
        // A grant carrying more than read permissions is refused.
        refused(
            |v| v["permissions"]["checks"] = "write".into(),
            "more than read",
        );
        refused(
            |v| v["permissions"]["contents"] = "write".into(),
            "more than read",
        );
        refused(
            |v| v["permissions"]["pull_requests"] = "read".into(),
            "more than read",
        );
        refused(
            |v| v["permissions"] = serde_json::json!({}),
            "no permissions",
        );
        // Bound to a private repository, or to none.
        refused(
            |v| v["repository"]["private"] = true.into(),
            "one public repository",
        );
        refused(
            |v| v["repository"] = serde_json::Value::Null,
            "one public repository",
        );
        // Expired, or about to.
        refused(|v| v["expiresAt"] = (NOW - 1).into(), "expired");
        refused(|v| v["expiresAt"] = (NOW + 30).into(), "expired");
        // Not a token this reader will put in a header.
        refused(|v| v["token"] = "a\r\nX-Evil: 1".into(), "no usable token");
        // The host's own refusal, its words cleaned.
        refused(
            |v| {
                v["state"] = "refused".into();
                v["reason"] = "GitHub minted a grant broader\u{7} than asked".into();
            },
            "the host minted no feed grant (GitHub minted a grant broader  than asked)",
        );
        refused(|v| v["version"] = 2.into(), "could not be read");
        assert!(matches!(parse(b"{", NOW), Slot::Refused(_)));
        assert!(matches!(
            parse(&vec![b' '; MAX_FILE + 1], NOW),
            Slot::Refused(_)
        ));
    }

    /// GitHub as seen through the grant and anonymously, counted apart.
    struct GitHub {
        /// 0 ok, 401, or a quota pause in seconds (> 1000).
        granted: AtomicU64,
        with_grant: AtomicU64,
        anonymous: AtomicU64,
    }
    impl Net for Arc<GitHub> {
        fn fetch(&self, _url: &str, _timeout: Duration) -> Result<Fetched, Failure> {
            self.anonymous.fetch_add(1, SeqCst);
            Ok(Fetched {
                body: b"[]".to_vec(),
                more: false,
                backoff: None,
                moved: false,
            })
        }
        fn fetch_as(&self, url: &str, _t: Duration, token: &str) -> Result<Fetched, Refusal> {
            assert!(url.starts_with(API));
            assert!(token.starts_with("ghs_"));
            self.with_grant.fetch_add(1, SeqCst);
            match self.granted.load(SeqCst) {
                0 => Ok(Fetched {
                    body: b"[]".to_vec(),
                    more: false,
                    backoff: None,
                    moved: false,
                }),
                401 => Err(Refusal::Unauthorized),
                s => Err(Refusal::Failed(Failure::Quota(s))),
            }
        }
        fn raw(&self, _: Method, _: &str, _: Duration) -> Result<Raw, Failure> {
            Err(Failure::Invalid)
        }
    }

    fn reader(slot: Arc<Mutex<Slot>>, clock: Arc<AtomicU64>) -> (Live, Arc<GitHub>) {
        let github = Arc::new(GitHub {
            granted: AtomicU64::new(0),
            with_grant: AtomicU64::new(0),
            anonymous: AtomicU64::new(0),
        });
        let now = clock.clone();
        let mut live = Live::new(
            Box::new(github.clone()),
            Box::new(move || now.load(SeqCst)),
            Box::new(chrono::Utc::now),
        )
        .unwrap();
        live.grant = Grants::new(Box::new(move |_| slot.lock().unwrap().clone()));
        (live, github)
    }
    fn ready(generation: u64, expires_at: u64) -> Slot {
        Slot::Ready(Grant {
            generation,
            token: "ghs_test".into(),
            expires_at,
        })
    }
    fn read(live: &Live) -> Result<Fetched, Failure> {
        live.fetch(RELEASES, Instant::now() + Duration::from_secs(5))
    }

    #[test]
    fn a_usable_grant_carries_github_reads_and_no_row_note() {
        let slot = Arc::new(Mutex::new(ready(1, NOW + 3600)));
        let (live, github) = reader(slot, Arc::new(AtomicU64::new(NOW)));
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (1, 0)
        );
        assert_eq!(live.anonymous(), None);
        // Never to another host, not even GitHub's raw one.
        live.fetch(
            "https://raw.githubusercontent.com/a/b/main/x",
            Instant::now() + Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (1, 1)
        );
    }

    #[test]
    fn a_box_without_a_grant_reads_anonymously_and_says_nothing() {
        let slot = Arc::new(Mutex::new(Slot::Unconfigured));
        let (live, github) = reader(slot, Arc::new(AtomicU64::new(NOW)));
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (0, 1)
        );
        assert_eq!(live.anonymous(), None);
    }

    #[test]
    fn an_expired_or_over_broad_grant_falls_back_and_says_so() {
        let slot = Arc::new(Mutex::new(Slot::Unconfigured));
        let clock = Arc::new(AtomicU64::new(NOW));
        let (live, github) = reader(slot.clone(), clock);
        let bytes = file(|v| v["expiresAt"] = (NOW - 5).into());
        *slot.lock().unwrap() = parse(&bytes, NOW);
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (0, 1)
        );
        assert!(live
            .anonymous()
            .unwrap()
            .contains("the feed grant has expired"));
        let bytes = file(|v| v["permissions"]["checks"] = "write".into());
        *slot.lock().unwrap() = parse(&bytes, NOW);
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (0, 2)
        );
        assert!(live
            .anonymous()
            .unwrap()
            .contains("more than read permissions, so it was refused"));
    }

    #[test]
    fn only_rows_read_from_github_say_they_went_anonymously() {
        let slot = Arc::new(Mutex::new(Slot::Refused(
            "the feed grant has expired".into(),
        )));
        let (live, _) = reader(slot.clone(), Arc::new(AtomicU64::new(NOW)));
        let row = |repo: Option<&str>| UpdateNotes {
            container: "c".into(),
            gap: None,
            build: None,
            repo: repo.map(str::to_owned),
            anonymous: None,
        };
        let of_kind = |kind: Kind| {
            live.inventory
                .values()
                .find(|s| s.kind == kind && s.repo != GARAGE)
                .map(|s| s.repo.clone())
                .unwrap()
        };
        let github = of_kind(Kind::Releases);
        let said = live.noted(row(Some(&github))).anonymous.unwrap();
        assert_eq!(
            said,
            "Read from GitHub anonymously, on your home's shared 60 requests an hour: the feed grant has expired."
        );
        assert_eq!(live.noted(row(Some(GARAGE))).anonymous, None);
        // A tag list is GitHub's too; python.org and postgresql.org are not,
        // though their bindings name a GitHub repo.
        assert!(live
            .noted(row(Some(&of_kind(Kind::Tags))))
            .anonymous
            .is_some());
        assert_eq!(
            live.noted(row(Some(&of_kind(Kind::Python)))).anonymous,
            None
        );
        assert_eq!(
            live.noted(row(Some(&of_kind(Kind::Postgres)))).anonymous,
            None
        );
        assert_eq!(live.noted(row(None)).anonymous, None);
        assert_eq!(live.noted(row(Some("not/registered"))).anonymous, None);
        *slot.lock().unwrap() = ready(1, NOW + 3600);
        assert_eq!(live.noted(row(Some(&github))).anonymous, None);
    }

    #[test]
    fn a_revoked_grant_is_dropped_until_the_next_generation() {
        let slot = Arc::new(Mutex::new(ready(1, NOW + 3600)));
        let (live, github) = reader(slot.clone(), Arc::new(AtomicU64::new(NOW)));
        github.granted.store(401, SeqCst);
        // One 401, then the same generation is not tried again: anonymous.
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (1, 1)
        );
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (1, 2)
        );
        assert!(live.anonymous().unwrap().contains("revoked"));
        // The host publishes the next generation; GitHub takes it.
        github.granted.store(0, SeqCst);
        *slot.lock().unwrap() = ready(2, NOW + 3600);
        assert_eq!(live.anonymous(), None);
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (2, 2)
        );
    }

    #[test]
    fn a_revocation_raced_by_a_new_generation_retries_once_with_it() {
        let (mut live, github) = reader(
            Arc::new(Mutex::new(Slot::Unconfigured)),
            Arc::new(AtomicU64::new(NOW)),
        );
        // Generation 1 on the first read of the slot, 2 from then on: the
        // host published the next grant while the first was being refused.
        let reads = AtomicU64::new(0);
        live.grant = Grants::new(Box::new(move |_| {
            ready(1 + reads.fetch_add(1, SeqCst).min(1), NOW + 3600)
        }));
        github.granted.store(401, SeqCst);
        read(&live).unwrap();
        // Both generations tried once (GitHub refuses both here), then
        // anonymous: never a loop.
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (2, 1)
        );
    }

    #[test]
    fn quota_pauses_the_grant_alone_and_its_allowance_is_bounded() {
        let slot = Arc::new(Mutex::new(ready(1, NOW + 7200)));
        let clock = Arc::new(AtomicU64::new(NOW));
        let (live, github) = reader(slot, clock.clone());
        // GitHub's quota reply under the grant: anonymous now, the grant
        // paused for the time GitHub named.
        github.granted.store(1800, SeqCst);
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (1, 1)
        );
        assert!(live.anonymous().unwrap().contains("allowance is spent"));
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (1, 2)
        );
        // Past the pause, the grant again.
        github.granted.store(0, SeqCst);
        clock.store(NOW + 1801, SeqCst);
        assert_eq!(live.anonymous(), None);
        read(&live).unwrap();
        assert_eq!(
            (
                github.with_grant.load(SeqCst),
                github.anonymous.load(SeqCst)
            ),
            (2, 2)
        );
        // The reader's own share: HOURLY requests a window, then anonymous.
        clock.store(NOW + 9000, SeqCst);
        for _ in 0..HOURLY {
            read(&live).unwrap();
        }
        assert_eq!(github.with_grant.load(SeqCst), 2 + u64::from(HOURLY));
        read(&live).unwrap();
        assert_eq!(github.with_grant.load(SeqCst), 2 + u64::from(HOURLY));
        assert!(live.anonymous().unwrap().contains("allowance is spent"));
    }
}
