//! Build script: embed the git commit hash as `DOVAH_GIT_HASH`
//! so the startup log names the exact build (E2 measurement
//! build — a phone log must be attributable to a config AND a
//! commit). "unknown" when git is unavailable (a source
//! tarball, no repo) — the build never fails for this.
//!
//! Re-runs when the commit changes: `.git/HEAD` plus the
//! branch ref it points at (a plain `git commit` updates the
//! ref, not HEAD).

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is always set"),
    );
    let git = |args: &[&str]| -> Option<String> {
        Command::new("git")
            .args(args)
            .current_dir(&manifest_dir)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let hash = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=DOVAH_GIT_HASH={hash}");
    if let Some(git_dir) = git(&["rev-parse", "--absolute-git-dir"]) {
        let git_dir = PathBuf::from(git_dir);
        println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
        if let Ok(head) = std::fs::read_to_string(git_dir.join("HEAD")) {
            if let Some(refname) = head.trim().strip_prefix("ref: ") {
                println!(
                    "cargo:rerun-if-changed={}",
                    git_dir.join(refname.trim()).display()
                );
            }
        }
    }
}
