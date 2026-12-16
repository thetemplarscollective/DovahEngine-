//! Build script: embed the git commit hash as `DOVAH_GIT_HASH`
//! so the startup log names the exact build (E2 measurement
//! build — a phone log must be attributable to a config AND a
//! commit). "unknown" when git is unavailable (a source
//! tarball, no repo) — the build never fails for this.
//!
//! Re-runs when the commit changes: `.git/HEAD` plus the
//! branch ref it points at (a plain `git commit` updates the
//! ref, not HEAD).
//!
//! Also emits the FFmpeg link directives for the xwm module
//! (audio slice 2, §229/§232 design): the LGPL FFmpeg 8.1.4
//! static build lives outside the repo; its location comes
//! from `DOVAH_FFMPEG_DIR`, defaulting to
//! `~/workspace/ffmpeg-lgpl` on the dev box. The Android
//! ARM64 build of the same configure line will point the
//! env var at its own install — no code change.

use std::path::PathBuf;
use std::process::Command;

/// Link the LGPL FFmpeg static libs (avformat, avcodec,
/// swresample, avutil + the system m/pthread they need).
/// A missing install is a loud cargo warning here and a
/// link error naming the missing library later — never a
/// silent skip, because the xwm decoder must not vanish
/// from a build unnoticed.
fn ffmpeg_link() {
    println!("cargo:rerun-if-env-changed=DOVAH_FFMPEG_DIR");
    let dir = match std::env::var("DOVAH_FFMPEG_DIR") {
        Ok(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join("workspace")
            .join("ffmpeg-lgpl"),
    };
    let lib_dir = dir.join("lib");
    if !lib_dir.join("libavcodec.a").exists() {
        println!(
            "cargo:warning=DOVAH_FFMPEG_DIR: no libavcodec.a under {} — \
             the xwm decoder needs the LGPL FFmpeg build (§229); \
             set DOVAH_FFMPEG_DIR to its install prefix",
            lib_dir.display()
        );
    }
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    for lib in ["avformat", "avcodec", "swresample", "avutil"] {
        println!("cargo:rustc-link-lib=static={lib}");
    }
    println!("cargo:rustc-link-lib=m");
    println!("cargo:rustc-link-lib=pthread");
}

fn main() {
    // The installed FFmpeg static libs are x86_64 host
    // builds; Android waits for the ARM64 build of the
    // same configure line (mod xwm is gated to match).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        ffmpeg_link();
    }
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
