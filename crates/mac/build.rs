//! `screencapturekit` links Swift's compatibility libraries but only looks
//! for them in a full Xcode toolchain. With just the Command Line Tools they
//! are in `<CLT>/usr/lib/swift/macosx`, so add the active toolchain's Swift
//! library directory to the search path (it reaches every binary that links
//! sr-mac).
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let Ok(out) = Command::new("xcrun").args(["--find", "swiftc"]).output() else {
        println!("cargo:warning=xcrun not found; Swift libraries may not link");
        return;
    };
    if !out.status.success() {
        println!("cargo:warning=`xcrun --find swiftc` failed; Swift libraries may not link");
        return;
    }
    // <toolchain>/usr/bin/swiftc → <toolchain>/usr/lib/swift/macosx
    let swiftc = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let dir = swiftc
        .parent()
        .and_then(Path::parent)
        .map(|usr| usr.join("lib/swift/macosx"));
    if let Some(dir) = dir.filter(|d| d.is_dir()) {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
}
