//! The pages are the browser's build (controller-web/build.mjs), put in the
//! executable. A debug build without them carries one line saying so, for
//! clippy and the tests; a release without them fails.
use std::path::PathBuf;

const COMMANDS: &[&str] = &[
    "bootstrap",
    "act",
    "computer",
    "ask_computer",
    "join",
    "code",
    "removal",
    "report",
    "inventory",
];

fn main() {
    let pages = PathBuf::from("../../ui/dist/controller");
    println!("cargo:rerun-if-changed={}", pages.display());
    if !pages.join("index.html").is_file() {
        assert!(
            std::env::var("PROFILE").as_deref() != Ok("release"),
            "no pages in ui/dist/controller: run node controller-web/build.mjs"
        );
        let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it")).join("pages");
        std::fs::create_dir_all(&out).expect("the build directory is writable");
        std::fs::write(
            out.join("index.html"),
            "<!doctype html><title>Daedalus</title><p>Built without its pages.</p>",
        )
        .expect("the build directory is writable");
        let config = serde_json::json!({"build": {"frontendDist": out}}).to_string();
        println!("cargo:rustc-env=TAURI_CONFIG={config}");
        std::env::set_var("TAURI_CONFIG", config);
    }
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS))
            .windows_attributes(
                tauri_build::WindowsAttributes::new().window_icon_path("../assets/icon.ico"),
            ),
    )
    .expect("the app's configuration");
}
