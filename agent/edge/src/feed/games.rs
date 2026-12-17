//! Public game feeds. No update authority. The supplied reader must enforce a
//! total deadline, response limit, no redirects and no credentials. A partial
//! snapshot cannot establish freshness or a complete changelog.
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

const PAPER: &str = "https://fill.papermc.io/v3/projects/paper";
const MOJANG: &str = "https://launchercontent.mojang.com/v2";
const MANIFEST: &str = "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json";
const WUBE: &str = "https://factorio.com/api/latest-releases";
const GRAPH: &str = "https://updater.factorio.com/get-available-versions";
const NEWS: &str = "https://factorio.com/blog/rss";
const WIKI: &str = "https://wiki.factorio.com/api.php?action=parse&format=json&formatversion=2&prop=wikitext&page=Version_history%2F";

type Reader<'a> = dyn FnMut(&str) -> Option<Vec<u8>> + 'a;
fn read<T: serde::de::DeserializeOwned>(fetch: &mut Reader<'_>, url: &str) -> Option<T> {
    let bytes = fetch(url)?;
    if bytes.len() > 4 * 1024 * 1024 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn number(s: &str) -> Option<u32> {
    if !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}
fn version(s: &str) -> Option<[u32; 3]> {
    if s.len() > 32 {
        return None;
    }
    let mut parts = s.split('.');
    let v = [
        number(parts.next()?)?,
        number(parts.next()?)?,
        number(parts.next().unwrap_or("0"))?,
    ];
    parts.next().is_none().then_some(v)
}
fn series(s: &str) -> Option<String> {
    let [major, minor, _] = version(s)?;
    (s.matches('.').count() == 2).then(|| format!("{major}.{minor}.0"))
}

#[derive(Deserialize)]
struct Build {
    id: u32,
    time: String,
    channel: String,
    #[serde(default)]
    commits: Vec<Commit>,
}
#[derive(Deserialize)]
struct Commit {
    sha: String,
    time: String,
    message: String,
}
fn day(s: &str) -> Option<&str> {
    let d = s.get(..10)?;
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()?;
    Some(d)
}
impl Build {
    fn stable(&self) -> bool {
        matches!(self.channel.as_str(), "RECOMMENDED" | "STABLE")
    }
    fn option(&self, v: &str, new_game: bool) -> Value {
        json!({"version":v,"build":self.id.to_string(),"channel":self.channel,"date":day(&self.time),"preRelease":!self.stable(),"newGame":new_game})
    }
    fn valid(&self) -> bool {
        self.id > 0
            && day(&self.time).is_some()
            && !self.channel.is_empty()
            && self.channel.len() <= 32
            && self.commits.iter().all(|c| {
                c.sha.len() == 40
                    && c.sha.bytes().all(|b| b.is_ascii_hexdigit())
                    && day(&c.time).is_some()
            })
    }
}
fn paper(fetch: &mut Reader<'_>, v: &str) -> Option<Vec<Build>> {
    version(v)?;
    let mut list: Vec<Build> = read(fetch, &format!("{PAPER}/versions/{v}/builds"))?;
    list.sort_unstable_by_key(|b| Reverse(b.id));
    if list.windows(2).any(|w| w[0].id == w[1].id) || !list.iter().all(Build::valid) {
        return None;
    }
    Some(list)
}

fn commits(list: &[Build], pin: Option<u32>) -> Vec<Value> {
    // Older first. For a different game only the newest fifteen are shown.
    let mut out = Vec::new();
    for b in list {
        if pin.is_some_and(|id| b.id <= id || b.channel != "STABLE") {
            continue;
        }
        for c in b.commits.iter().rev() {
            let subject = c.message.lines().next().unwrap_or_default();
            let subject = if pin.is_none() {
                format!("#{} {subject}", b.id)
            } else {
                subject.into()
            };
            out.push(
                json!({"sha":&c.sha[..7],"date":day(&c.time),"subject":subject,
                "url":format!("https://github.com/PaperMC/Paper/commit/{}",c.sha)}),
            );
            if pin.is_none() && out.len() == 15 {
                out.reverse();
                return out;
            }
        }
    }
    out.reverse();
    out
}

/// The caller merges minecraft.latestVersion, builds and update separately.
pub fn minecraft(
    pin: &str,
    build: &str,
    mut fetch: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Option<Value> {
    let pinned = version(pin)?;
    let id = number(build).filter(|id| *id > 0)?;
    let manifest: Value = read(&mut fetch, MANIFEST)?;
    let latest = manifest["latest"]["release"].as_str()?;
    let newest = version(latest)?;
    let project: Value = read(&mut fetch, PAPER)?;
    let mut versions = BTreeMap::new();
    for series in project["versions"].as_object()?.values() {
        for entry in series.as_array()? {
            let v = entry.as_str()?;
            if let Some(n) = version(v).filter(|n| *n > pinned) {
                if versions.insert(n, v).is_some_and(|prev| prev != v) {
                    return None;
                }
            }
        }
    }
    // Do not turn a stale pin or a malformed index into unlimited fan-out.
    let mut partial = versions.len() > 8;
    let mut latest_stable = None;
    let mut latest_build = None;
    let mut stable = Vec::new();
    let mut preview = Vec::new();
    let mut new_commits = None;
    let mut builds = None;
    for v in versions.values().rev().take(8).copied().chain([pin]) {
        let Some(list) = paper(&mut fetch, v) else {
            partial = true;
            continue;
        };
        let new_game = v != pin;
        if new_game && new_commits.is_none() && !list.is_empty() {
            new_commits = Some(commits(&list, None));
        }
        if !new_game {
            let running = list.iter().find(|b| b.id == id);
            partial |= running.is_none();
            builds = Some(
                json!({"running":build,"builtOn":running.and_then(|b|day(&b.time)),"behind":commits(&list,Some(id)),
            "note":running.is_none().then_some("The pinned build is not in Paper’s list for this version — it may have aged out.")}),
            );
        }
        if v == latest {
            latest_stable = list.iter().find(|b| b.stable()).map(|b| b.id.to_string());
            latest_build = list
                .first()
                .map(|b| json!({"build":b.id.to_string(),"channel":b.channel}));
        }
        let mut eligible = list.iter().filter(|b| new_game || b.id > id);
        if let Some(b) = eligible.clone().next().filter(|b| !b.stable()) {
            preview.push(b.option(v, new_game));
        }
        if let Some(b) = eligible.find(|b| b.stable()) {
            stable.push(b.option(v, new_game));
        }
    }
    stable.extend(preview);
    let notes = if newest > pinned {
        mojang_notes(&mut fetch, pinned, newest, &mut partial).unwrap_or_else(|| {
            partial = true;
            vec![]
        })
    } else {
        vec![]
    };
    let builds=builds.unwrap_or_else(||json!({"running":build,"builtOn":null,"behind":[],"note":"Could not reach the PaperMC build API."}));
    Some(
        json!({"partial":partial,"minecraft":{"latestVersion":latest},"builds":builds,
        "update":{"mojangAhead":newest>pinned,"paperForLatest":{"stable":latest_stable,"newest":latest_build},
        "options":stable,"notes":notes,"commits":{"running":null,"builtOn":null,"behind":new_commits.unwrap_or_default(),"note":null}}}),
    )
}

fn mojang_notes(
    fetch: &mut Reader<'_>,
    pin: [u32; 3],
    latest: [u32; 3],
    partial: &mut bool,
) -> Option<Vec<Value>> {
    let index: Value = read(fetch, &format!("{MOJANG}/javaPatchNotes.json"))?;
    let mut wanted = BTreeMap::new();
    for e in index["entries"].as_array()? {
        if e["type"] != "release" {
            continue;
        }
        let Some(n) = e["version"].as_str().and_then(version) else {
            continue;
        };
        if n > pin && n <= latest {
            wanted.insert(n, e);
        }
    }
    *partial |= wanted.len() > 4 || !wanted.contains_key(&latest);
    let mut out = Vec::new();
    for e in wanted.values().rev().take(4) {
        let v = e["version"].as_str()?;
        let path = e["contentPath"].as_str()?;
        if path.len() > 256
            || !path.ends_with(".json")
            || path.split('/').any(|s| {
                matches!(s, "" | "." | "..")
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            })
        {
            return None;
        }
        let file: Option<Value> = read(fetch, &format!("{MOJANG}/{path}"));
        let body = file.as_ref().and_then(|f| f["body"].as_str());
        let (sections, truncated) = html(body.unwrap_or_default());
        *partial |= body.is_none();
        out.push(json!({"version":v,"date":e["date"].as_str().and_then(day).unwrap_or_default(),
            "url":format!("https://minecraft.wiki/w/Java_Edition_{v}"),"sections":sections,"truncated":truncated}));
    }
    Some(out)
}

// Decode once, for text nodes only.
fn entities(s: &str) -> String {
    let mut parts = s.split('&');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (ch, tail) = match part.split_once(';') {
            Some(("amp", tail)) => ('&', tail),
            Some(("lt", tail)) => ('<', tail),
            Some(("gt", tail)) => ('>', tail),
            Some(("quot", tail)) => ('"', tail),
            Some(("#39", tail)) => ('\'', tail),
            Some(("nbsp", tail)) => (' ', tail),
            Some(("#8212", tail)) => ('—', tail),
            _ => ('&', part),
        };
        out.push(ch);
        out.push_str(tail);
    }
    out
}
fn plain(s: &str) -> String {
    entities(s).split_whitespace().collect::<Vec<_>>().join(" ")
}
fn html(s: &str) -> (Vec<Value>, bool) {
    let mut sections = Vec::new();
    let mut name = String::new();
    let mut item = String::new();
    let mut items = Vec::new();
    let mut truncated = false;
    let mut heading = false;
    let mut bullet = false;
    // An opening li also closes an omitted end tag in the launcher feed.
    for chunk in s.split('<').skip(1).chain(["h1>"]) {
        let Some((tag, text)) = chunk.split_once('>') else {
            continue;
        };
        let tag = tag
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(tag.as_str(), "li" | "/li" | "/ul" | "h1" | "h2") {
            let label = plain(&item);
            if !label.is_empty() {
                if items.len() < 12 {
                    items.push(label)
                } else {
                    truncated = true;
                }
            }
            item.clear();
            bullet = tag == "li";
        }
        match tag.as_str() {
            "h1" | "h2" => {
                let title = plain(&name);
                if !title.is_empty() && !items.is_empty() {
                    if sections.len() < 14 {
                        sections.push(json!({"name":title,"items":items}));
                    } else {
                        truncated = true;
                    }
                }
                name.clear();
                items.clear();
                heading = true;
            }
            "/h1" | "/h2" => heading = false,
            _ => {}
        }
        if heading {
            name.push_str(text);
        } else if bullet {
            item.push_str(text);
        }
    }
    (sections, truncated)
}

// Wube's graph is authoritative for intervening versions. Never invent an
// arithmetic path through pulled releases, or offer a downgrade.
fn chain(pin: &str, stable: &str, graph: &Value) -> Option<Vec<String>> {
    let mut next = BTreeMap::new();
    for edge in graph["core-linux_headless64"].as_array()? {
        if let (Some(a), Some(b)) = (edge["from"].as_str(), edge["to"].as_str()) {
            next.insert(a, b);
        }
    }
    let mut path = Vec::new();
    let mut at = pin;
    for _ in 0..40 {
        let target = *next.get(at)?;
        series(target)?;
        if version(target)? <= version(at)? {
            return None;
        }
        path.push(target.to_string());
        if target == stable {
            return Some(path);
        }
        at = target;
    }
    None
}
pub fn factorio(pin: &str, mut fetch: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<Value> {
    series(pin)?;
    let latest: Value = read(&mut fetch, WUBE)?;
    let stable = latest["stable"]["headless"].as_str()?;
    series(stable)?;
    let mut partial = false;
    let mut behind = Vec::new();
    let mut options = Vec::new();
    if version(stable)? > version(pin)? {
        options.push(json!({"version":stable}));
        behind = read(&mut fetch, GRAPH)
            .and_then(|graph| chain(pin, stable, &graph))
            .unwrap_or_else(|| {
                partial = true;
                vec![stable.to_owned()]
            });
    }
    let wanted: Vec<_> = if behind.is_empty() {
        vec![pin]
    } else {
        behind.iter().map(String::as_str).collect()
    };
    let mut pages = BTreeSet::new();
    let mut notes = BTreeMap::new();
    for &v in wanted.iter().rev() {
        let key = series(v)?;
        if pages.len() >= 4 || !pages.insert(key.clone()) {
            continue;
        }
        let page: Option<Value> = read(&mut fetch, &format!("{WIKI}{key}"));
        if let Some(source) = page.as_ref().and_then(|p| p["parse"]["wikitext"].as_str()) {
            wiki(source, &key, &wanted, &mut notes);
        }
    }
    let changelog: Vec<_> = wanted
        .iter()
        .rev()
        .filter_map(|v| notes.remove(*v))
        .collect();
    partial |= changelog.len() != wanted.len();
    let news = fetch(NEWS)
        .filter(|b| b.len() <= 4 * 1024 * 1024)
        .and_then(|b| atom(std::str::from_utf8(&b).ok()?))
        .unwrap_or_else(|| {
            partial = true;
            vec![]
        });
    Some(
        json!({"partial":partial,"factorio":{"stable":stable,"behind":behind},"options":options,"news":news,"changelog":changelog}),
    )
}

fn atom(xml: &str) -> Option<Vec<Value>> {
    if !xml.contains("</feed>") {
        return None;
    }
    let mut out = Vec::new();
    for entry in xml.split("<entry").skip(1) {
        let (body, _) = entry.split_once("</entry>")?;
        let title = body
            .split_once("<title")?
            .1
            .split_once('>')?
            .1
            .split_once("</title>")?
            .0
            .trim();
        if title.is_empty() {
            continue;
        }
        let url = body
            .split_once("<link")
            .and_then(|(_, s)| s.split_once('>'))
            .and_then(|(tag, _)| tag.split_once("href=\""))
            .and_then(|(_, s)| s.split_once('"'))
            .map_or("https://factorio.com/blog", |(s, _)| s);
        let path = url
            .strip_prefix("https://factorio.com/")
            .or_else(|| url.strip_prefix("https://www.factorio.com/"))?;
        if path.len() > 512
            || path.split('/').any(|s| matches!(s, "." | ".."))
            || !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._/".contains(&b))
        {
            return None;
        }
        let date = body
            .split_once("<updated>")
            .and_then(|(_, s)| day(s))
            .unwrap_or_default();
        let lower = title.to_ascii_lowercase();
        let kind = if lower.contains("released")
            || lower
                .split("version ")
                .skip(1)
                .any(|s| s.starts_with(|c: char| c.is_ascii_digit()))
        {
            "release"
        } else if lower.contains("friday facts") {
            "fff"
        } else {
            "post"
        };
        out.push(json!({"title":entities(title),"date":date,"url":url,"kind":kind}));
        if out.len() == 6 {
            break;
        }
    }
    Some(out)
}

fn clean(s: &str) -> String {
    let mut text = String::new();
    let mut rest = s;
    while let Some((before, after)) = rest.split_once('[') {
        text.push_str(before);
        if let Some(link) = after.strip_prefix('[') {
            let Some((label, tail)) = link.split_once("]]") else {
                text.push('[');
                rest = after;
                break;
            };
            text.push_str(label.split_once('|').map_or(label, |(_, name)| name));
            rest = tail;
        } else if after.starts_with("https://") || after.starts_with("http://") {
            let Some((label, tail)) = after.split_once(']') else {
                text.push('[');
                rest = after;
                break;
            };
            if let Some((_, name)) = label.split_once(char::is_whitespace) {
                text.push_str(name);
            }
            rest = tail;
        } else {
            text.push('[');
            rest = after;
        }
    }
    text.push_str(rest);
    let plain = text.replace("'''", "").replace("''", "");
    plain
        .trim()
        .trim_end_matches("(more)")
        .trim_end_matches("()")
        .trim()
        .to_owned()
}

fn wiki(source: &str, key: &str, wanted: &[&str], notes: &mut BTreeMap<String, Value>) {
    let mut lines = source.lines().peekable();
    let heading = |line: &str| line.starts_with("==") && !line.starts_with("===");
    while let Some(header) = lines.next() {
        if !heading(header) {
            continue;
        }
        let Some(v) = header[2..].trim().strip_suffix("==").map(str::trim) else {
            continue;
        };
        if series(v).as_deref() != Some(key) || !wanted.contains(&v) {
            continue;
        }
        let mut sections = Vec::new();
        let mut truncated = false;
        let mut date = "";
        while let Some(line) = lines.next_if(|s| !heading(s)) {
            if let Some(d) = line.strip_prefix("Date:") {
                date = d.trim();
            }
            let Some(name) = line
                .trim_end()
                .strip_prefix("===")
                .and_then(|s| s.strip_suffix("==="))
                .map(str::trim)
            else {
                continue;
            };
            if name.contains('=') {
                continue;
            }
            let mut items = Vec::new();
            while let Some(content) = lines.next_if(|s| !s.starts_with("==")) {
                if let Some(item) = content.strip_prefix("* ") {
                    if items.len() < 10 {
                        items.push(clean(item));
                    } else {
                        truncated = true;
                    }
                }
            }
            sections.push(json!({"name":name,"items":items}));
        }
        notes.insert(v.to_owned(),json!({"version":v,"date":date,"url":format!("https://wiki.factorio.com/Version_history/{key}#{v}"),"sections":sections,"truncated":truncated}));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn bytes(v: Value) -> Option<Vec<u8>> {
        serde_json::to_vec(&v).ok()
    }
    #[test]
    fn paper_builds_keep_stable_and_preview_separate() {
        let mut requested = Vec::new();
        let out=minecraft("26.9","4",|url|{
            requested.push(url.to_owned());
            match url{
                MANIFEST=>bytes(json!({"latest":{"release":"26.10"}})),
                PAPER=>bytes(json!({"versions":{"26":["26.9","26.10","26.10-rc1","../../x"]}})),
                "https://fill.papermc.io/v3/projects/paper/versions/26.9/builds"=>bytes(json!([
                    {"id":4,"time":"2026-09-01","channel":"STABLE"},
                    {"id":5,"time":"2026-09-02","channel":"STABLE"},
                    {"id":6,"time":"2026-09-03","channel":"ALPHA"}
                ])),
                "https://fill.papermc.io/v3/projects/paper/versions/26.10/builds"=>bytes(json!([
                    {"id":1,"time":"2026-10-01","channel":"RECOMMENDED"},
                    {"id":2,"time":"2026-10-02","channel":"BETA","commits":[{"sha":"a".repeat(40),"time":"2026-10-02","message":"subject\nbody"}]}
                ])),
                "https://launchercontent.mojang.com/v2/javaPatchNotes.json"=>bytes(json!({"entries":[{"type":"release","version":"26.10","contentPath":"notes/test.json"}]})),
                "https://launchercontent.mojang.com/v2/notes/test.json"=>bytes(json!({"body":"<h1>Fixes</h1><ul><li>One &amp; two<ul><li>Three</ul></ul>"})),
                _=>panic!()
            }
        }).unwrap();
        let update = &out["update"];
        assert_eq!(out["partial"], false);
        assert_eq!(requested.len(), 6);
        assert_eq!(out["builds"]["builtOn"], "2026-09-01");
        assert_eq!(
            update["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["build"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["1", "5", "2", "6"]
        );
        assert_eq!(
            update["paperForLatest"],
            json!({"stable":"1","newest":{"build":"2","channel":"BETA"}})
        );
        assert_eq!(update["commits"]["behind"][0]["subject"], "#2 subject");
        assert_eq!(
            update["notes"][0]["sections"],
            json!([{"name":"Fixes","items":["One & two","Three"]}])
        );
    }
    #[test]
    fn never_follow_provided_urls() {
        assert!(minecraft("../../x", "4", |_| panic!()).is_none());
        assert!(factorio("../bad", |_| panic!()).is_none());
        for path in [
            "//evil.test/file.json",
            "../x.json",
            "https://evil.test/a.json",
            "%2e%2e/test.json",
        ] {
            let mut calls = 0;
            assert!(mojang_notes(
                &mut |_| {
                    calls += 1;
                    bytes(
                        json!({"entries":[{"version":"1.2","type":"release","contentPath":path}]}),
                    )
                },
                [1, 1, 0],
                [1, 2, 0],
                &mut false
            )
            .is_none());
            assert_eq!(calls, 1);
        }
        assert!(atom(
            "<feed><entry><title>News</title><link href=\"https://evil.test\"/></entry></feed>"
        )
        .is_none());
        assert_eq!(entities("&amp;lt;"), "&lt;");
        let (sections, truncated) =
            html(&format!("<h1>Fixes</h1><ul>{}</ul>", "<li>item".repeat(13)));
        assert_eq!(sections[0]["items"].as_array().unwrap().len(), 12);
        assert!(truncated);
    }
    #[test]
    fn wube_follows_headless_graph_across_series() {
        let out=factorio("2.0.9",|url|match url{
            WUBE=>bytes(json!({"stable":{"headless":"2.1.1"},"experimental":{"headless":"2.2.0"}})),
            GRAPH=>bytes(json!({"core-linux_headless64":[{"from":"2.0.9","to":"2.0.10"},{"from":"2.0.10","to":"2.1.1"}]})),
            NEWS=>Some(br#"<feed><entry><title>Friday Facts &amp; News</title><link href="https://factorio.com/blog/post/fff-1"/><updated>2026-09-01</updated></entry></feed>"#.to_vec()),
            _ if url==format!("{WIKI}2.0.0")=>bytes(json!({"parse":{"wikitext":"== 2.0.10 ==\nDate: 01.02.2026\n=== Changes ===\n* Old"}})),
            _ if url==format!("{WIKI}2.1.0")=>bytes(json!({"parse":{"wikitext":"== 2.1.1 ==\nDate: 03.04.2026\n=== Fixes ===\n* Fixed [[thing|a thing]] ([https://forums.factorio.com/1 more])\n=== Changes ===\n* New"}})),
            _=>panic!()
        }).unwrap();
        assert_eq!(out["partial"], false);
        assert_eq!(out["options"], json!([{"version":"2.1.1"}]));
        assert_eq!(out["factorio"]["behind"], json!(["2.0.10", "2.1.1"]));
        assert_eq!(
            out["changelog"][0]["sections"][0]["items"],
            json!(["Fixed a thing"])
        );
        assert_eq!(out["changelog"][0]["sections"][1]["items"], json!(["New"]));
        assert_eq!(out["changelog"][1]["version"], "2.0.10");
        assert_eq!(out["news"][0]["kind"], "fff");
    }
    #[test]
    fn pulled_versions_and_downgrades_are_not_full_paths() {
        let reply = |url: &str| match url {
            WUBE => bytes(json!({"stable":{"headless":"2.0.10"}})),
            GRAPH => bytes(json!({"core-linux_headless64":[{"from":"2.0.9","to":"2.0.9"}]})),
            _ => None,
        };
        let gap = factorio("2.0.9", reply).unwrap();
        assert_eq!(gap["partial"], true);
        assert_eq!(gap["factorio"]["behind"], json!(["2.0.10"]));
        let ahead = factorio("2.0.11", reply).unwrap();
        assert_eq!(ahead["factorio"]["behind"], json!([]));
        assert_eq!(ahead["options"], json!([]));
    }
}
