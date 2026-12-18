//! Emits `MUMO_BUILD_NUMBER` (the short git revision, or `GITHUB_SHA` on CI)
//! for `app_info.rs`, ported from the previous Tauri build script.

fn git(args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()
        .map(|text| text.trim().to_owned())
}

fn emit_build_number() {
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    let branch = git(&["symbolic-ref", "--quiet", "HEAD"]);
    let mut watched_any = false;
    for name in [Some("HEAD"), Some("packed-refs"), branch.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(path) = git(&["rev-parse", "--path-format=absolute", "--git-path", name]) {
            println!("cargo:rerun-if-changed={path}");
            watched_any = true;
        }
    }
    if !watched_any {
        // Watch the workspace `.git/HEAD` so recreating `.git` invalidates this build script.
        if let Some(root) = std::env::var_os("CARGO_MANIFEST_DIR").and_then(|dir| {
            std::path::Path::new(&dir)
                .parent()?
                .parent()
                .map(std::path::Path::to_path_buf)
        }) {
            println!(
                "cargo:rerun-if-changed={}",
                root.join(".git").join("HEAD").display()
            );
        }
    }
    let revision = std::env::var("GITHUB_SHA")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| git(&["rev-parse", "HEAD"]));
    if let Some(number) = revision
        .as_deref()
        .and_then(|sha| sha.get(..7))
        .filter(|number| number.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        println!("cargo:rustc-env=MUMO_BUILD_NUMBER={number}");
    }
}

fn main() {
    emit_build_number();
}
