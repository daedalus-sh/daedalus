//! Every `files/*.json`, compiled in: a new tool is a new file there, and no
//! line of Rust or Nix.

use std::fmt::Write;

fn main() {
    println!("cargo:rerun-if-changed=files");
    let mut files: Vec<_> = std::fs::read_dir("files")
        .expect("files/")
        .map(|e| e.expect("a file").path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut out = String::from("pub(crate) const FILES: &[(&str, &str)] = &[\n");
    for f in files {
        println!("cargo:rerun-if-changed={}", f.display());
        let id = f
            .file_stem()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        let text = std::fs::read_to_string(&f).expect("a tool's file");
        writeln!(out, "    ({id:?}, {text:?}),").expect("a string takes any line");
    }
    out.push_str("];\n");
    let dir = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(std::path::Path::new(&dir).join("files.rs"), out).expect("writing files.rs");
}
