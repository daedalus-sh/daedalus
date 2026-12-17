//! Dormant MCP discovery and scope check. No network listener, live
//! credentials, execution or second authority. A candidate still needs
//! current controller approval before any handler can run.
use serde_json::{value::RawValue, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io};
use subtle::ConstantTimeEq;

const SCHEMAS: &str = include_str!("../../controller-core/catalog/mcp-tools.json");
const OPERATIONS: &str = include_str!("../../controller-core/catalog/mcp.json");

struct Operation {
    id: String,
    write: bool,
}
struct Door {
    lists: BTreeMap<String, Vec<Box<RawValue>>>,
    tools: BTreeMap<(String, String), Operation>,
    grants: Vec<Grant>,
}
struct Grant {
    digest: [u8; 32],
    write: bool,
    revoked: bool,
}

impl Door {
    fn open(rows: &str, schemas: &str, grants: Vec<Grant>) -> Option<Self> {
        let lists: BTreeMap<String, Vec<Box<RawValue>>> = serde_json::from_str(schemas).ok()?;
        let registrations: Vec<(String, String, String, String)> =
            serde_json::from_str(rows).ok()?;
        let mut pending = BTreeMap::new();
        for (path, name, id, mode) in registrations {
            let write = match mode.as_str() {
                "R" => false,
                "W" => true,
                _ => return None,
            };
            if id.is_empty()
                || !matches!(path.as_str(), "/mcp" | "/mcp/aoe" | "/mcp/league")
                || pending
                    .insert((path, name), Operation { id, write })
                    .is_some()
            {
                return None;
            }
        }
        let mut tools = BTreeMap::new();
        if lists.len() != 3 {
            return None;
        }
        for (path, docs) in &lists {
            if docs.is_empty() {
                return None;
            }
            for doc in docs {
                let tool: Value = serde_json::from_str(doc.get()).ok()?;
                let key = (path.clone(), tool["name"].as_str()?.to_owned());
                let op = pending.remove(&key)?;
                if tool["annotations"]["readOnlyHint"].as_bool()? == op.write
                    || tool["description"].as_str()?.is_empty()
                    || tool["inputSchema"]["type"] != "object"
                {
                    return None;
                }
                tools.insert(key, op);
            }
        }
        if !pending.is_empty() {
            return None;
        }
        let mut hashes = std::collections::BTreeSet::new();
        if grants.iter().any(|g| !hashes.insert(g.digest)) {
            return None;
        }
        Some(Self {
            lists,
            tools,
            grants,
        })
    }

    fn authenticate(&self, header: &str) -> Option<&Grant> {
        let (scheme, token) = header.split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("Bearer")
            || token.is_empty()
            || token.len() > 1024
            || !token.bytes().all(|b| b.is_ascii_graphic())
        {
            return None;
        }
        let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        self.grants
            .iter()
            .find(|g| bool::from(g.digest.ct_eq(&digest)) && !g.revoked)
    }
    fn list(&self, header: &str, path: &str) -> Option<String> {
        self.authenticate(header)?;
        serde_json::to_string(self.lists.get(path)?).ok()
    }
    fn candidate(&self, header: &str, path: &str, name: &str) -> Option<&str> {
        let grant = self.authenticate(header)?;
        let op = self.tools.get(&(path.to_owned(), name.to_owned()))?;
        (!op.write || grant.write).then_some(op.id.as_str())
    }
}

fn fixture(write: bool) -> Grant {
    Grant {
        digest: Sha256::digest(b"offline-fixture").into(),
        write,
        revoked: false,
    }
}
pub fn check() -> io::Result<()> {
    let header = "Bearer offline-fixture";
    let invalid = || io::Error::other("incompatible MCP contract");
    for write in [false, true] {
        let mut door = Door::open(OPERATIONS, SCHEMAS, vec![fixture(write)]).ok_or_else(invalid)?;
        let expected: BTreeMap<String, Box<RawValue>> =
            serde_json::from_str(SCHEMAS).map_err(|_| invalid())?;
        for (path, n) in [("/mcp", 40), ("/mcp/league", 4), ("/mcp/aoe", 5)] {
            if door.lists.get(path).map(Vec::len) != Some(n)
                || door.list(header, path).as_deref() != expected.get(path).map(|v| v.get())
                || door.list("Bearer wrong", path).is_some()
            {
                return Err(invalid());
            }
        }
        for ((path, name), op) in &door.tools {
            let wanted = (!op.write || write).then_some(op.id.as_str());
            if door.candidate(header, path, name) != wanted {
                return Err(invalid());
            }
        }
        door.grants[0].revoked = true;
        if door.list(header, "/mcp").is_some()
            || door.candidate(header, "/mcp/aoe", "aoe.name").is_some()
        {
            return Err(invalid());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_contract_and_synthetic_import() {
        check().unwrap();
    }
    #[test]
    fn never_infer_scope_from_a_tool_name() {
        let door = Door::open(OPERATIONS, SCHEMAS, vec![fixture(false)]).unwrap();
        let header = "Bearer offline-fixture";
        assert!(door.candidate(header, "/mcp/aoe", "aoe.name").is_none());
        assert!(door.candidate(header, "/mcp", "aoe.now").is_none());
        assert!(door.candidate(header, "/mcp/aoe", "aoe.now").is_some());
        assert!(door.list(header, "/mcp/other").is_none());
        assert!(Door::open(OPERATIONS, SCHEMAS, vec![fixture(true), fixture(false)]).is_none());
        for bad in [
            "",
            "Basic offline-fixture",
            "Bearer offline-fixture\n",
            "Bearer ",
        ] {
            assert!(door.list(bad, "/mcp").is_none());
        }
        for drift in [
            OPERATIONS.replace("aoe.name", "aoe.read"),
            OPERATIONS.replace("\"W\"", "\"R\""),
        ] {
            assert!(Door::open(&drift, SCHEMAS, vec![]).is_none());
        }
    }
}
