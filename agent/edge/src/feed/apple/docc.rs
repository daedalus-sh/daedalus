//! Apple DocC. Only fixed developer.apple.com pages are request targets.
//! Document references contribute plain text, never a destination.
use serde_json::{json, Value};

pub struct Page {
    pub request: String,
    pub url: String,
}

/// Try the minor (including a supplied .0), then the major. Patches share
/// their minor's notes. iOS and iPadOS share pages, watchOS has its own.
pub fn pages(os: &str, version: &str) -> Option<Vec<Page>> {
    let product = match os {
        "macos" => "macos",
        "ios" | "ipados" => "ios-ipados",
        "watchos" => "watchos",
        _ => return None,
    };
    if version.len() > 11 {
        return None;
    }
    let parts: Vec<_> = version.split('.').collect();
    if parts.len() > 3
        || parts[0] == "0"
        || parts.iter().any(|s| {
            !(1..=3).contains(&s.len())
                || !s.bytes().all(|b| b.is_ascii_digit())
                || s.len() > 1 && s.starts_with('0')
        })
    {
        return None;
    }
    let major = parts[0];
    let page = |line: &str| {
        let path = format!("documentation/{product}-release-notes/{product}-{line}-release-notes");
        Page {
            request: format!("https://developer.apple.com/tutorials/data/{path}.json"),
            url: format!("https://developer.apple.com/{path}"),
        }
    };
    let mut result = Vec::new();
    if let Some(minor) = parts.get(1) {
        result.push(page(&format!("{major}_{minor}")));
    }
    result.push(page(major));
    Some(result)
}

// One title can appear in many references. Charge every expansion, even if
// whitespace or issue numbers later disappear from the projected item.
fn inline(node: &Value, refs: &Value, left: &mut usize, depth: u8) -> Option<String> {
    let Some(children) = node.get("inlineContent") else {
        return Some(String::new());
    };
    let mut out = String::new();
    for child in children.as_array()? {
        let nested;
        let text = match child.get("type")?.as_str()? {
            "text" => child["text"].as_str()?,
            "codeVoice" => child["code"].as_str()?,
            "reference" => {
                let id = child["identifier"].as_str()?;
                refs[id]["title"]
                    .as_str()
                    .unwrap_or_else(|| id.rsplit('/').next().unwrap_or_default())
            }
            _ if child.get("inlineContent").is_some() => {
                nested = inline(child, refs, left, depth.checked_sub(1)?)?;
                &nested
            }
            _ => child["text"].as_str().unwrap_or_default(),
        };
        if out.len() + text.len() > 16 * 1024 {
            return None;
        }
        *left = left.checked_sub(text.len())?;
        out.push_str(text);
    }
    Some(out.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn without_issues(s: &str) -> &str {
    let mut text = s.trim();
    while let Some((prefix, id)) = text.strip_suffix(')').and_then(|v| v.rsplit_once('(')) {
        let digits = id.strip_prefix("FB").unwrap_or(id);
        if digits.len() < 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        text = prefix.trim_end();
    }
    text
}

/// The first content section is authoritative. A valid page can have zero
/// bullets. An absent content section or an over-budget page is not evidence.
pub fn parse(bytes: &[u8]) -> Option<Value> {
    if bytes.len() > 4 * 1024 * 1024 {
        return None;
    }
    let doc: Value = serde_json::from_slice(bytes).ok()?;
    let content = doc["primaryContentSections"]
        .as_array()?
        .iter()
        .find(|s| s["kind"] == "content")?["content"]
        .as_array()?;
    let mut out: Vec<Value> = Vec::new();
    let mut area = "General";
    let mut kind = "Notes";
    let mut left = 512 * 1024;
    let mut count = 0;
    for block in content {
        match block["type"].as_str()? {
            "heading" => {
                let text = block["text"].as_str()?.trim();
                if text.len() > 256 {
                    return None;
                }
                match block["level"].as_u64()? {
                    3 => {
                        area = text;
                        kind = "Notes";
                    }
                    4 => kind = text,
                    _ => {}
                }
            }
            "unorderedList" => {
                for item in block["items"].as_array()? {
                    count += 1;
                    if count > 2048 {
                        return None;
                    }
                    let mut line = String::new();
                    for p in item["content"].as_array()? {
                        if !line.is_empty() {
                            line.push(' ');
                        }
                        line.push_str(&inline(p, &doc["references"], &mut left, 12)?);
                        if line.len() > 16 * 1024 {
                            return None;
                        }
                    }
                    let text = without_issues(&line);
                    if text.is_empty() {
                        continue;
                    }
                    let i = out
                        .iter()
                        .position(|v| v["area"] == area && v["kind"] == kind)
                        .unwrap_or(out.len());
                    if i == out.len() {
                        if i >= 256 {
                            return None;
                        }
                        out.push(json!({"area":area,"kind":kind,"items":[]}));
                    }
                    out[i]["items"]
                        .as_array_mut()?
                        .push(Value::String(text.into()));
                }
            }
            _ => {}
        }
    }
    Some(Value::Array(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_product_and_version_derive_the_destination() {
        for (os, product) in [
            ("macos", "macos"),
            ("ios", "ios-ipados"),
            ("ipados", "ios-ipados"),
            ("watchos", "watchos"),
        ] {
            let rows = pages(os, "26.6.2").unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].request, format!("https://developer.apple.com/tutorials/data/documentation/{product}-release-notes/{product}-26_6-release-notes.json"));
            assert_eq!(rows[1].url, format!("https://developer.apple.com/documentation/{product}-release-notes/{product}-26-release-notes"));
            assert_eq!(pages(os, "26").unwrap().len(), 1);
            assert!(pages(os, "26.0").unwrap()[0]
                .url
                .ends_with("-26_0-release-notes"));
        }
        assert!(pages("https://wrong.example", "26").is_none());
        for v in [
            "", "0", "26.06", "26..1", "26.1.1.1", "26.0.1/a", "26%2f", "26#x", "26?x", "26.1\n",
        ] {
            assert!(pages("ios", v).is_none());
        }
    }

    fn bullet(inline: Value) -> Value {
        json!({"type":"unorderedList","items":[{"content":[{"inlineContent":inline}]}]})
    }

    fn notes(blocks: Value, title: &str) -> Option<Value> {
        let doc = json!({"primaryContentSections":[{"kind":"content","content":blocks}],
            "references":{"doc://a/foo":{"title":title,"url":"https://wrong.example"}}});
        parse(&serde_json::to_vec(&doc).unwrap())
    }

    #[test]
    fn folds_repeated_lists_and_keeps_short_parentheses() {
        let first = bullet(
            json!([{"type":"text","text":" Fixed:  "},{"type":"codeVoice","code":"diskutil"},
            {"type":"text","text":" (1) (123456789) (FB123456)"}]),
        );
        let second = bullet(
            json!([{"type":"emphasis","inlineContent":[{"type":"text","text":"See "},
            {"type":"reference","identifier":"doc://a/foo"},{"type":"text","text":"."}]}]),
        );
        let third = bullet(json!([{"type":"reference","identifier":"doc://x/bar"}]));
        let blocks = json!([
            {"type":"heading","level":3,"text":" Messages "},
            {"type":"heading","level":4,"text":"Resolved Issues"},
            first, second, {"type":"heading","level":3,"text":"General"}, third
        ]);
        assert_eq!(
            notes(blocks, "the guide").unwrap(),
            json!([
                {"area":"Messages","kind":"Resolved Issues","items":["Fixed: diskutil (1)","See the guide."]},
                {"area":"General","kind":"Notes","items":["bar"]}
            ])
        );
    }

    #[test]
    fn reject_unbounded_expansion_and_malformed_documents() {
        let mut nested = json!([{"type":"text","text":"ok"}]);
        for _ in 0..13 {
            nested = json!([{"type":"strong","inlineContent":nested}]);
        }
        assert!(notes(json!([bullet(nested)]), "").is_none());
        let link = bullet(json!([{"type":"reference","identifier":"doc://a/foo"}]));
        assert!(notes(Value::Array(vec![link; 65]), &"x".repeat(8192)).is_none());
        assert!(parse(b"{}").is_none());
        assert_eq!(notes(json!([]), "").unwrap(), json!([]));
    }
}
