use super::*;
use std::fs;

/// A list with one tool at `version` on `computers`.
pub fn list(version: &str, computers: &[&str]) -> List {
    let on: BTreeMap<&str, &str> = computers.iter().map(|c| (*c, "install")).collect();
    let print = serde_json::json!({"sha256": "ab".repeat(32), "size": 7});
    let text = serde_json::json!({"schemaVersion": 1, "tools": {"codex": {
        "version": version, "builds": {"linux-x64": print}, "computers": on}}});
    List::read(text.to_string().as_bytes()).unwrap()
}

struct Site {
    dir: PathBuf,
    shared: Shared,
    wrong: Option<String>,
}
impl Site {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tools-{name}-{}", crate::util::mint_id()));
        fs::create_dir_all(&dir).unwrap();
        let shared = Shared::new(
            crate::core::role::Role::plain(),
            Default::default(),
            Default::default(),
            Default::default(),
            Shutdown::new(),
        );
        Self {
            dir,
            shared,
            wrong: None,
        }
    }
    fn write(&self, file: &str, text: &[u8]) {
        fs::write(self.dir.join(file), text).unwrap();
    }
    /// What the home's own session is told after a look at the file.
    fn told(&mut self) -> Option<Vec<String>> {
        let file = self.dir.join("tools.json");
        look(&file, Some(&self.dir), &self.shared, &mut self.wrong);
        let answer = (self.shared.tools).take_report(Default::default(), &Default::default());
        Some(answer.wanted?.into_iter().map(|w| w.version).collect())
    }
}
impl Drop for Site {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_home_follows_the_file_but_not_while_it_may_be_taken_back() {
    let mut site = Site::new("follow");
    assert_eq!(site.told(), None, "no file says nothing");
    site.write("tools.json", &list("1.0.0", &[HOME]).write());
    assert_eq!(site.told(), Some(vec!["1.0.0".into()]));

    site.write("tools-update-status.json", br#"{"state":"running"}"#);
    site.write("tools.json", &list("2.0.0", &[HOME]).write());
    assert_eq!(site.told(), Some(vec!["1.0.0".into()]));
    site.write("tools-update-status.json", br#"{"state":"done"}"#);
    assert_eq!(site.told(), Some(vec!["2.0.0".into()]));

    // One that does not read changes nothing on any computer.
    site.write("tools.json", b"{");
    assert_eq!(site.told(), Some(vec!["2.0.0".into()]));
    assert!(site.wrong.is_some());
    // Off the list: told so, with nothing to keep.
    site.write("tools.json", &list("2.0.0", &[]).write());
    assert_eq!(site.told(), Some(vec![]));
}

#[test]
fn a_computer_gets_its_own_lines_alone() {
    let (a, b) = ("0123456789abcdef", "fedcba9876543210");
    let l = list("1.0.0", &[HOME, a]);
    assert_eq!(lines(&l, a).len(), 1);
    assert!(lines(&l, b).is_empty());
    let sent = &lines(&l, a)[0];
    assert_eq!((&*sent.tool, sent.take_over), ("codex", false));
    assert_eq!(sent.builds["linux-x64"].size, 7);
    // What travels names no address and no command.
    let wire = serde_json::to_value(sent).unwrap();
    let mut keys: Vec<_> = wire.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["builds", "tool", "version"]);
}

/// What agents of other releases say of themselves, and what the home makes
/// of it.
#[test]
fn an_older_agent_is_shown_as_such_and_is_told_nothing_it_minds() {
    let said = |allow: serde_json::Value, tools: serde_json::Value| {
        let doc = serde_json::json!({"version": "0.50.0", "allow": allow, "tools": tools});
        let doc: crate::core::status::StatusDocument = serde_json::from_value(doc).unwrap();
        reach(true, Some(&doc))
    };
    let switches = |entry: &str| {
        let s = serde_json::json!([{"entry": entry, "label": "x", "what": "y", "on": true}]);
        move |entries: serde_json::Value| serde_json::json!({"entries": entries, "switches": s})
    };
    let none = || serde_json::Value::Null;
    let report = || serde_json::json!({"tools": []});
    // From before the list: no switch of that name, whatever else is on.
    assert_eq!(said(switches("runners")(none()), none()), ToolsReach::Old);
    assert_eq!(
        said(serde_json::json!({"entries": null}), none()),
        ToolsReach::Old
    );
    let now = switches("tools");
    assert_eq!(said(now(serde_json::json!([])), report()), ToolsReach::Off);
    let on = || now(serde_json::json!(["tools"]));
    assert_eq!(said(on(), none()), ToolsReach::Nobody);
    assert_eq!(said(on(), report()), ToolsReach::Here);
    assert_eq!(reach(false, None), ToolsReach::Away);
}
