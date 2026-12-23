//! The files the clients take from the declarations: the browser's functions
//! with their types (`ui/src/server/`), the tools Settings counts, the phone's
//! names, and the names the pages inside the phone's app may ask for. This fails
//! when one is not what the declarations say; `DAEDALUS_TS_WRITE=1` writes them
//! (`agent/gate.sh gen`).
#![cfg(unix)] // Windows checks out other line ends.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use daedalus_controller_core::operations::{all, offered, Mode};

const HEADER: &str =
    "// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.\n";
const SERVER: &str = "ui/src/server";
const PHONE: &str = "ios/Packages/DaedalusKit/Sources/DaedalusFeature/Core/PhoneOperation.swift";
const PHONE_PAGE: &str = "ios/Packages/DaedalusKit/Sources/DaedalusFeature/Core/PageAction.swift";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The types a signature names, all of them `operation-types.ts`'s.
fn named(text: &str) -> BTreeSet<&str> {
    // A quoted word is a value: every second part between quotes.
    text.split('\'')
        .step_by(2)
        .flat_map(|part| part.split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| word.starts_with(|c: char| c.is_ascii_uppercase()))
        .filter(|word| !["Partial", "Pick", "Record"].contains(word))
        .collect()
}

fn browser() -> BTreeMap<String, String> {
    let mut modules: BTreeMap<&str, (BTreeSet<&str>, String)> = BTreeMap::new();
    for action in all() {
        let Some((module, function)) = action.browser else {
            continue;
        };
        let (id, answers) = (action.id, action.answers);
        assert!(!answers.is_empty(), "{id} says nothing of what it answers");
        let takes = match action.takes {
            "" => "undefined",
            takes => takes,
        };
        let mode = match action.mode {
            Mode::Read => 'R',
            Mode::Write => 'W',
        };
        let (types, body) = modules.entry(module).or_default();
        types.extend(named(takes));
        types.extend(named(answers));
        *body += &format!(
            "\nexport const {function} = operation<\n  {takes},\n  {answers}\n>('{id}', '{mode}')\n"
        );
    }
    let file = |(module, (types, body)): (&str, (BTreeSet<&str>, String))| {
        let types: Vec<_> = types.into_iter().collect();
        // An integration's functions live with its page, and take their types there.
        let folder = format!("nix/modules/{module}");
        let own = root().join(&folder).join("actions.rs").exists();
        let (path, lib, from) = match own {
            true => (
                format!("{folder}/page/server.ts"),
                "@daedalus/ui/lib",
                "./read",
            ),
            false => (
                format!("{SERVER}/{module}.ts"),
                "../lib",
                "../lib/operation-types",
            ),
        };
        let import = match types.as_slice() {
            [] => String::new(),
            types => format!(
                "import type {{\n  {},\n}} from '{from}'\n",
                types.join(",\n  ")
            ),
        };
        let text = format!("{HEADER}import {{ operation }} from '{lib}/operation'\n{import}{body}");
        (path, text)
    };
    modules.into_iter().map(file).collect()
}

fn tools() -> String {
    let mut text = format!("{HEADER}export const MCP_TOOLS = [\n");
    for (action, _) in offered("/mcp") {
        let scope = match action.mode {
            Mode::Read => "read",
            Mode::Write => "write",
        };
        text += &format!("  {{ name: '{}', scope: '{scope}' }},\n", action.id);
    }
    text + "] as const\n"
}

fn phone() -> String {
    let mut text =
        format!("{HEADER}enum PhoneOperation: String, Codable, CaseIterable, Sendable {{\n");
    for action in all().filter(|a| a.phone.is_some()) {
        let mut words = action.id.split(['.', '_']);
        let mut case = words.next().unwrap_or_default().to_owned();
        for word in words {
            let (first, rest) = word.split_at(1);
            case += &first.to_ascii_uppercase();
            case += rest;
        }
        text += &format!("    case {case} = \"{}\"\n", action.id);
    }
    text + "}\n"
}

/// What the pages ask for, held by the app around them: it sends no other name,
/// and keeps no answer but those named.
fn phone_page() -> String {
    let list = |words: &[&str]| {
        let each: Vec<_> = words.iter().map(|w| format!("\"{w}\"")).collect();
        format!("[{}]", each.join(", "))
    };
    let mut names = String::new();
    let mut kept = String::new();
    for action in all().filter(|a| a.browser.is_some()) {
        names += &format!("        \"{}\",\n", action.id);
        if let Some(k) = action.kept {
            let (by, only) = (list(k.by), list(k.only));
            kept += &format!("        \"{}\": Kept(by: {by}, only: {only}),\n", action.id);
        }
    }
    format!(
        "{HEADER}nonisolated enum PageAction {{\n    static let names: Set<String> = [\n{names}    ]\n    \
         /// The answers the app may keep, by the inputs that decide it.\n    \
         static let kept: [String: Kept] = [\n{kept}    ]\n}}\n"
    )
}

#[test]
fn the_clients_files_are_what_the_declarations_say() {
    let root = root();
    let mut files = browser();
    files.insert(format!("{SERVER}/mcp-tools.ts"), tools());
    files.insert(PHONE.to_owned(), phone());
    files.insert(PHONE_PAGE.to_owned(), phone_page());
    let write = std::env::var_os("DAEDALUS_TS_WRITE").is_some();
    let mut stale = Vec::new();
    for (path, text) in &files {
        let at = root.join(path);
        if fs::read_to_string(&at).ok().as_ref() == Some(text) {
            continue;
        }
        if write {
            fs::write(&at, text).unwrap_or_else(|e| panic!("{path}: {e}"));
        } else {
            stale.push(path.clone());
        }
    }
    // Nothing else lives there: a file no action asks for is a leftover.
    let there = fs::read_dir(root.join(SERVER)).expect(SERVER);
    for at in there.map(|entry| entry.expect(SERVER).path()) {
        let name = PathBuf::from(SERVER).join(at.file_name().expect("a name"));
        if files.contains_key(&name.to_string_lossy().into_owned()) {
            continue;
        }
        if write {
            fs::remove_file(&at).unwrap_or_else(|e| panic!("{}: {e}", at.display()));
        } else {
            stale.push(name.to_string_lossy().into_owned());
        }
    }
    assert!(
        stale.is_empty(),
        "not what the declarations say (run agent/gate.sh gen): {stale:?}"
    );
}
