//! Only metadata from the workflow directory of the approved repository.
//! A listing supplies a file identity. The provider cannot supply a URL.
use super::{Binding, Read, LIMIT};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const DIR: &str = ".github/workflows/";
const MAX_FILE: usize = 256 * 1024;
const MAX_ITEMS: usize = 100;

#[derive(Deserialize)]
struct Entry {
    name: String,
    path: String,
    r#type: String,
    size: usize,
    sha: String,
}

#[derive(Debug)]
pub struct Workflow<'a> {
    binding: Binding<'a>,
    path: String,
    sha: String,
    size: usize,
}

#[derive(Deserialize)]
struct File {
    path: String,
    sha: String,
    r#type: String,
    encoding: String,
    content: String,
    #[serde(default)]
    truncated: bool,
}

impl<'a> Binding<'a> {
    pub fn workflow_directory(self) -> Option<String> {
        self.request(Read::Workflows)?;
        Some(format!("/repos/{}/contents/.github/workflows", self.repo))
    }

    pub fn workflow_files(self, current: Option<Self>, bytes: &[u8]) -> Option<Vec<Workflow<'a>>> {
        if current != Some(self) || bytes.len() > LIMIT {
            return None;
        }
        self.workflow_directory()?;
        let entries: Vec<Entry> = serde_json::from_slice(bytes).ok()?;
        if entries.len() > MAX_ITEMS {
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut files = Vec::new();
        for e in entries {
            if e.r#type != "file" || !(e.name.ends_with(".yaml") || e.name.ends_with(".yml")) {
                continue;
            }
            if !super::segment(&e.name)
                || e.path.strip_prefix(DIR) != Some(&e.name)
                || e.size > MAX_FILE
                || e.sha.len() != 40
                || !e.sha.bytes().all(|b| b.is_ascii_hexdigit())
                || !seen.insert(e.path.clone())
            {
                return None;
            }
            files.push(Workflow {
                binding: self,
                path: e.path,
                sha: e.sha,
                size: e.size,
            });
        }
        Some(files)
    }
}
impl Workflow<'_> {
    pub fn path(&self) -> String {
        format!("/repos/{}/contents/{}", self.binding.repo, self.path)
    }
    pub fn project(&self, current: Option<Binding<'_>>, bytes: &[u8]) -> Option<Value> {
        if current != Some(self.binding) || bytes.len() > MAX_FILE * 2 {
            return None;
        }
        let file: File = serde_json::from_slice(bytes).ok()?;
        if file.truncated
            || file.r#type != "file"
            || file.encoding != "base64"
            || file.sha != self.sha
            || file.path != self.path
        {
            return None;
        }
        let data = STANDARD
            .decode(file.content.replace(['\r', '\n'], ""))
            .ok()?;
        if data.len() != self.size {
            return None;
        }
        scan(std::str::from_utf8(&data).ok()?)
    }
}

fn list(s: &str) -> impl Iterator<Item = &str> {
    s.trim_matches(['[', ']'])
        .split(',')
        .map(|x| x.trim().trim_matches(['\'', '"']))
        .filter(|x| !x.is_empty())
}

// Tolerant metadata scan like the web reader. No YAML execution or evaluation
// of expressions. Do not inspect a script's indented body as workflow keys.
fn scan(text: &str) -> Option<Value> {
    let mut name = None;
    let mut triggers = Vec::new();
    let mut crons = Vec::new();
    let mut runners = Vec::new();
    let mut matrix = Vec::new();
    let mut uses = Vec::new();
    let mut seen = BTreeSet::new();
    let mut jobs = 0;
    let mut section = "";
    let mut block = None;
    for line in text.lines() {
        let raw = line.trim_start();
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        let indent = line.len() - raw.len();
        if block.is_some_and(|n| indent > n) {
            continue;
        }
        block = None;
        if indent == 0 {
            section = "";
        }
        let item = raw.strip_prefix("- ").unwrap_or(raw);
        let Some((key, rest)) = item.split_once(':') else {
            if indent == 2 && section == "on" && raw.starts_with("- ") {
                triggers.push(item.trim());
            }
            continue;
        };
        let key = key.trim_matches(['\'', '"']);
        let v = rest.trim();
        if v.starts_with(['|', '>']) {
            block = Some(indent);
            continue;
        }
        if indent == 0 {
            section = key;
            match key {
                "name" if !v.is_empty() => name = Some(v),
                "on" => triggers.extend(list(v)),
                _ => {}
            }
            continue;
        }
        if indent == 2 {
            match section {
                "jobs" => jobs += 1,
                "on" => triggers.push(key),
                _ => {}
            }
        }
        let value = v.trim_matches(['\'', '"']);
        match key {
            "cron" if section == "on" => crons.push(value),
            "os" if section == "jobs" && v.starts_with('[') => matrix.extend(list(v)),
            "runs-on" if section == "jobs" && !v.is_empty() => runners.push(v),
            "uses"
                if section == "jobs"
                    && !value.starts_with("./")
                    && !value.starts_with("docker://") =>
            {
                let path = value.split(['@', ' ']).next()?;
                let (owner, tail) = path.split_once('/')?;
                let repo = tail.split('/').next()?;
                if !super::segment(owner) || !super::segment(repo) {
                    return None;
                }
                if seen.insert((owner, repo)) {
                    uses.push(format!("{owner}/{repo}"));
                }
            }
            _ => {}
        }
    }
    let mut runs_on = Vec::new();
    for runner in runners {
        if runner.len() > 1024 || matrix.len() > 128 || matrix.iter().any(|x| x.len() > 128) {
            return None;
        }
        if runner.starts_with('[') {
            runs_on.push(list(runner).collect::<Vec<_>>().join(", "));
        } else if runner.contains("${{") && !matrix.is_empty() {
            runs_on.extend(matrix.iter().map(|s| s.to_string()));
        } else {
            runs_on.push(runner.trim_matches(['\'', '"']).to_owned());
        }
        if runs_on.len() > 1024 {
            return None;
        }
    }
    Some(
        json!({"name":name,"triggers":triggers,"crons":crons,"runsOn":runs_on,"uses":uses,"jobs":jobs}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const GRANT: Binding<'static> = Binding {
        repo: "org/app",
        installation: 7,
        generation: 1,
    };
    fn fixture() -> (Value, Value) {
        let text = include_str!("workflow.yml");
        let mut item = json!({"name":"check.yml","path":".github/workflows/check.yml","sha":"a".repeat(40),"size":text.len(),"type":"file"});
        let list = json!([item]);
        item["encoding"] = json!("base64");
        item["content"] = json!(STANDARD.encode(text));
        (list, item)
    }

    #[test]
    fn bind_each_file_to_the_directory_and_current_grant() {
        let (mut list, mut file) = fixture();
        let files = GRANT
            .workflow_files(Some(GRANT), list.to_string().as_bytes())
            .unwrap();
        let read = &files[0];
        assert_eq!(
            read.path(),
            "/repos/org/app/contents/.github/workflows/check.yml"
        );
        let project = |v: &Value| read.project(Some(GRANT), v.to_string().as_bytes());
        let expected: Value = serde_json::from_str(include_str!("workflow.expected.json")).unwrap();
        assert_eq!(project(&file), Some(expected));
        assert!(read.project(None, file.to_string().as_bytes()).is_none());
        assert!(read
            .project(
                Some(Binding {
                    generation: 2,
                    ..GRANT
                }),
                file.to_string().as_bytes()
            )
            .is_none());
        file["sha"] = json!("b".repeat(40));
        assert!(project(&file).is_none());
        file["sha"] = list[0]["sha"].clone();
        file["truncated"] = json!(true);
        assert!(project(&file).is_none());
        for bad in [
            "../file.yml",
            "other.yml",
            "dir/file.yml",
            "x?test.yml",
            "%2e.yml",
        ] {
            list[0]["path"] = json!(format!("{DIR}{bad}"));
            assert!(GRANT
                .workflow_files(Some(GRANT), list.to_string().as_bytes())
                .is_none());
        }
    }
    #[test]
    fn ignore_script_body_and_expand_only_bounded_lists() {
        let text="on: [push, schedule]\njobs:\n  build:\n    runs-on: [linux, x64]\n    steps:\n      - run: |\n          uses: no/script@main\n          runs-on: no\n      - uses: ./local\n";
        let v = scan(text).unwrap();
        assert_eq!(v["uses"], json!([]));
        assert_eq!(v["runsOn"], json!(["linux, x64"]));
    }
}
