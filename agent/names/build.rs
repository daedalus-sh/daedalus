//! names.json as Rust: each key a constant (`macService` is `MAC_SERVICE`),
//! and a macro of the same name in small letters (`mac_service!()`), because
//! `concat!` takes a literal and not a constant.

use std::fmt::Write;

fn main() {
    println!("cargo:rerun-if-changed=names.json");
    let text = std::fs::read_to_string("names.json").expect("names.json");
    let names: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&text).expect("names.json is an object");
    let mut out = String::new();
    for (key, value) in &names {
        let value = value.as_str().expect("every name is a string");
        assert!(!value.is_empty(), "{key} is empty");
        let mut name = String::new();
        for c in key.chars() {
            if c.is_ascii_uppercase() {
                name.push('_');
            }
            name.push(c.to_ascii_lowercase());
        }
        let constant = name.to_ascii_uppercase();
        writeln!(
            out,
            "/// `{key}` in names.json.\npub const {constant}: &str = {value:?};\n\
             /// `{key}` in names.json, as a literal.\n#[macro_export]\n\
             macro_rules! {name} {{ () => {{ {value:?} }}; }}"
        )
        .expect("a string takes any line");
    }
    let dir = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(std::path::Path::new(&dir).join("names.rs"), out).expect("writing names.rs");
}
