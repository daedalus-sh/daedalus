//! What the vendor says about a Minecraft account, as `profileOf(uuid)`
//! reads it for the roster (`app/src/core/site/players.ts`, `loadProfile`
//! and `faceOf`): the name Mojang's session server has for the uuid now,
//! the skin's arm model and whether a cape is worn (from the base64
//! `textures` property), and the face at 32 px from crafthead as a `data:`
//! URL, so the browser asks no third party for it.
//!
//! Each function takes one reply as the reader got it and answers what
//! Node's loader makes of the same reply. Where Node's loader throws (a
//! profile that is JSON `null`, a `properties` that is no list), the whole
//! Minecraft tab fails in Node; here the row is the thinner one instead.
use serde_json::{json, Value};

pub(super) const SESSION: &str = "https://sessionserver.mojang.com/session/minecraft/profile/";
pub(super) const FACE: &str = "https://crafthead.net/avatar/";
/// `faceOf`: a face larger than this is no face.
pub(super) const FACE_MAX: usize = 64_000;

/// `uuid.replaceAll('-', '')` for a roster uuid, which is 32 hex digits
/// dashed or bare; anything else is not asked.
pub(super) fn bare(uuid: &str) -> Option<String> {
    let b: String = uuid.chars().filter(|c| *c != '-').collect();
    (uuid.len() <= 36 && b.len() == 32 && b.bytes().all(|c| c.is_ascii_hexdigit())).then_some(b)
}

/// One base64 character's value, either alphabet (Node reads both).
fn sextet(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// `Buffer.from(text, 'base64')`: characters outside the alphabet are
/// skipped, decoding stops at the first `=`, and a trailing group of two or
/// three characters gives one or two bytes.
fn unbase64(text: &str) -> Vec<u8> {
    let mut bits: Vec<u8> = Vec::new();
    for c in text.bytes() {
        if c == b'=' {
            break;
        }
        if let Some(v) = sextet(c) {
            bits.push(v);
        }
    }
    let mut out = Vec::with_capacity(bits.len() * 3 / 4);
    for chunk in bits.chunks(4) {
        let v = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (v(0) << 18) | (v(1) << 12) | (v(2) << 6) | v(3);
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        let keep = match chunk.len() {
            4 => 3,
            3 => 2,
            2 => 1,
            _ => 0,
        };
        out.extend_from_slice(&bytes[..keep]);
    }
    out
}

/// `bytes.toString('base64')`: the standard alphabet, padded.
fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (b(0) << 16) | (b(1) << 8) | b(2);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The model and the cape from a parsed `textures` blob, as the loader's
/// two expressions read it; `None` where the first one throws (a JSON `null`
/// blob, a `null` SKIN), which costs the row both.
fn worn(t: &Value) -> Option<(Value, bool)> {
    if t.is_null() {
        return None;
    }
    // `t.textures?.…`: only an object has members; a primitive's are
    // undefined, and `null?.x` is undefined too.
    let textures = t.get("textures").filter(|v| v.is_object());
    let model = match textures.and_then(|x| x.get("SKIN")) {
        None => Value::Null,
        Some(Value::Null) => return None,
        Some(skin) => {
            let slim = skin
                .get("metadata")
                .filter(|m| m.is_object())
                .and_then(|m| m.get("model"))
                .is_some_and(|m| m == "slim");
            Value::from(if slim { "slim" } else { "classic" })
        }
    };
    let cape = textures.is_some_and(|x| x.get("CAPE").is_some());
    Some((model, cape))
}

/// The session server's half: `None` when it gave no JSON (`!session.ok`),
/// else the name it has now and the skin's model and cape.
pub(super) fn session(body: Option<&[u8]>) -> Option<(Value, Value, bool)> {
    let v: Value = serde_json::from_slice(body?).ok()?;
    let name = v
        .get("name")
        .filter(|n| n.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    let textures = v
        .get("properties")
        .and_then(Value::as_array)
        .and_then(|ps| {
            ps.iter()
                .find(|p| p.get("name").is_some_and(|n| n == "textures"))
        })
        .and_then(|p| p.get("value"));
    let (model, cape) = textures
        .and_then(|t| {
            // `Buffer.from` of anything but a string throws, inside the try.
            let blob = t.as_str()?;
            let decoded = unbase64(blob);
            let parsed: Value = serde_json::from_str(&String::from_utf8_lossy(&decoded)).ok()?;
            worn(&parsed)
        })
        .unwrap_or((Value::Null, false));
    Some((name, model, cape))
}

/// `faceOf`: crafthead's reply as a `data:` URL, or null for anything but
/// a 2xx PNG of at most `FACE_MAX` bytes.
pub(super) fn face(status: u16, content_type: Option<&str>, body: &[u8]) -> Value {
    let png = content_type.is_some_and(|t| t.starts_with("image/png"));
    if !(200..300).contains(&status) || !png || body.len() > FACE_MAX {
        return Value::Null;
    }
    Value::from(format!("data:image/png;base64,{}", base64(body)))
}

/// `loadProfile`: the profile, or `None` when neither the session server
/// nor crafthead answered (Node's `null`, which its cache does not keep).
pub(super) fn profile(session: Option<(Value, Value, bool)>, head: Value) -> Option<Value> {
    if session.is_none() && head.is_null() {
        return None;
    }
    let (name, model, cape) = session.unwrap_or((Value::Null, Value::Null, false));
    Some(json!({"name": name, "model": model, "cape": cape, "head": head}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(v: &Value) -> String {
        base64(v.to_string().as_bytes())
    }

    #[test]
    fn base64_is_node_s() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(unbase64("Zm9v"), b"foo");
        assert_eq!(unbase64("Zm8"), b"fo");
        assert_eq!(unbase64("Zg"), b"f");
        assert_eq!(unbase64("Z"), b"");
        assert_eq!(unbase64("Zm 9\nv"), b"foo");
        assert_eq!(unbase64("Zm8=Zm9v"), b"fo");
        assert_eq!(unbase64("-_-_"), unbase64("+/+/"));
    }

    #[test]
    fn a_profile_reads_its_name_model_and_cape() {
        let blob = |t: Value| {
            json!({"name": "Alex", "properties": [{"name": "textures", "value": encoded(&t)}]})
                .to_string()
        };
        let slim = blob(json!({"textures": {"SKIN": {"metadata": {"model": "slim"}}, "CAPE": {}}}));
        assert_eq!(
            session(Some(slim.as_bytes())),
            Some((json!("Alex"), json!("slim"), true))
        );
        let plain = blob(json!({"textures": {"SKIN": {"url": "x"}}}));
        assert_eq!(
            session(Some(plain.as_bytes())),
            Some((json!("Alex"), json!("classic"), false))
        );
        let bare_skin = blob(json!({"textures": {}}));
        assert_eq!(
            session(Some(bare_skin.as_bytes())),
            Some((json!("Alex"), Value::Null, false))
        );
        // A null SKIN throws before the cape is read.
        let null_skin = blob(json!({"textures": {"SKIN": null, "CAPE": {}}}));
        assert_eq!(
            session(Some(null_skin.as_bytes())),
            Some((json!("Alex"), Value::Null, false))
        );
        assert_eq!(session(None), None);
        assert_eq!(session(Some(b"not json")), None);
        assert_eq!(
            session(Some(br#"{"name":7}"#)),
            Some((Value::Null, Value::Null, false))
        );
    }

    #[test]
    fn a_face_is_a_small_png() {
        assert_eq!(
            face(200, Some("image/png"), b"png"),
            json!("data:image/png;base64,cG5n")
        );
        assert_eq!(face(404, Some("image/png"), b"png"), Value::Null);
        assert_eq!(face(200, Some("text/html"), b"png"), Value::Null);
        assert_eq!(face(200, None, b"png"), Value::Null);
        assert_eq!(
            face(200, Some("image/png"), &[0; FACE_MAX + 1]),
            Value::Null
        );
        assert_eq!(profile(None, Value::Null), None);
        assert_eq!(
            profile(None, json!("data:x")).unwrap(),
            json!({"name": null, "model": null, "cape": false, "head": "data:x"})
        );
    }

    #[test]
    fn only_a_uuid_is_asked() {
        assert_eq!(
            bare("069a79f4-44e9-4726-a5be-fca90e38aaf5").as_deref(),
            Some("069a79f444e94726a5befca90e38aaf5")
        );
        assert_eq!(
            bare("069a79f444e94726a5befca90e38aaf5").as_deref(),
            Some("069a79f444e94726a5befca90e38aaf5")
        );
        for bad in [
            "",
            "../x",
            "069a79f4-44e9-4726-a5be-fca90e38aaf",
            "zz9a79f444e94726a5befca90e38aaf5",
        ] {
            assert_eq!(bare(bad), None, "{bad}");
        }
    }
}
