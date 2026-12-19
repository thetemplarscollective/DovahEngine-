//! Android data resolution + no-data message screen (M8).
//!
//! The APK must not bundle any Bethesda data, so on Android the game
//! files come from the phone itself. [`find_esm`] looks for
//! `Skyrim.esm` in the places Dylan can put it without a PC:
//!
//! 1. the Downloads folder (downloaded from his own Drive in the
//!    Drive app — one tap, no PC), readable once the app is granted
//!    "All files access" in Settings;
//! 2. the app's external files folder, for a file manager that can
//!    reach `Android/data/`;
//! 3. the app's internal files folder (for completeness — nothing
//!    Dylan can reach without adb, but free to check).
//!
//! The data folder for meshes/textures is the folder the ESM was
//! found in, so BSAs downloaded next to it resolve the same way as
//! on desktop.
//!
//! When the file is missing or unreadable, [`run_message_app`] runs
//! a minimal Bevy app whose whole screen tells Dylan exactly what
//! to do — the app never fails silently to a black screen.
//!
//! Route (a) from the M8 brief — downloading the ESM from Drive
//! inside the app — was rejected: Drive serves 100 MB+ files behind
//! a virus-scan confirmation page, so an in-app download needs
//! cookie handling (or a Drive API key) and breaks whenever Google
//! changes the flow. The Drive app on the phone already handles the
//! download properly, so the APK reads the file after Dylan
//! downloads it instead.
//!
//! M8.1: immersive fullscreen. The M8 playtest showed the Android
//! status bar overlapping the HEALTH bar and the gesture bar over
//! the quick slots. winit's Android `set_fullscreen` is a no-op
//! stub and cargo-apk exposes no theme setting, so this module
//! does it directly with JNI calls, ALL posted to the Java UI
//! thread: `Window.setFlags` for the status bar and
//! `View.setSystemUiVisibility` with the immersive-sticky flags
//! for the navigation bar. Re-applied whenever the window regains
//! focus — Android drops the flags on focus changes.
//!
//! v0.2.1: v0.2.0 called `AndroidApp::set_window_flags` — an NDK
//! call that touches the Activity's Window — directly from the
//! Rust thread. Once the window is attached, `Window.setFlags`
//! reaches `ViewRootImpl`, which throws
//! `CalledFromWrongThreadException` off the UI thread; the
//! exception stays pending on the Rust thread and ART aborts the
//! process at the next JNI call. That was the v0.2.0 crash on
//! launch ("this app has a bug", before any frame). No window
//! call ever runs on the Rust thread now — see
//! [`apply_immersive_mode`].

// Most things here are only called from the `#[cfg(target_os
// = "android")]` branch in `lib.rs` — except
// `disk_cache_dir`, which `run()` calls on every target
// (desktop is the A/B test path) — so on desktop the rest
// would all read as dead code. The allow is desktop-only: on
// Android, genuinely dead code in this module still warns.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use bevy::app::{App, Startup, Update};
use bevy::camera::ClearColor;
use bevy::color::Color;
use bevy::ecs::prelude::*;
use bevy::text::{FontSize, TextColor, TextFont};
use bevy::ui::widget::Text;
use bevy::ui::{AlignItems, FlexDirection, JustifyContent, Node, PositionType, Val};
// Android-only (the immersive focus system); gated so desktop
// builds don't warn on unused imports.
#[cfg(target_os = "android")]
use bevy::window::WindowFocused;
use std::fs::File;
use std::path::{Path, PathBuf};

/// The plugin file the test needs.
pub const ESM_FILE_NAME: &str = "Skyrim.esm";

/// Every game file the M8.1 build reads from Downloads, in the
/// order Dylan downloads them: (file name, size shown to Dylan).
/// The ESM is required; the BSAs are what turn placeholder boxes
/// into real meshes and textures. The provider opens every `*.bsa`
/// in the folder, so the BSA names only matter for the download
/// list — but they are the real archive names, so list them
/// exactly.
pub const DOWNLOADS_FILES: &[(&str, &str)] = &[
    ("Skyrim.esm", "238 MB"),
    ("Skyrim - Meshes0.bsa", "1.1 GB"),
    ("Skyrim - Meshes1.bsa", "356 MB"),
    ("Skyrim - Textures0.bsa", "625 MB"),
    ("Skyrim - Textures1.bsa", "1.4 GB"),
];

/// Total size of [`DOWNLOADS_FILES`], as shown to Dylan
/// (3,940,113,120 bytes).
pub const DOWNLOADS_TOTAL: &str = "about 3.7 GB";

/// Flags for `View.setSystemUiVisibility`:
/// SYSTEM_UI_FLAG_IMMERSIVE_STICKY (0x1000) | FULLSCREEN (0x4) |
/// HIDE_NAVIGATION (0x2) | LAYOUT_STABLE (0x100) |
/// LAYOUT_HIDE_NAVIGATION (0x200) | LAYOUT_FULLSCREEN (0x400).
/// `setSystemUiVisibility` is deprecated since API 30 (replaced by
/// WindowInsetsController) but still works on current Android,
/// and the flags form is one call instead of a controller dance.
const IMMERSIVE_UI_FLAGS: i32 = 0x1000 | 0x4 | 0x2 | 0x100 | 0x200 | 0x400;

/// `WindowManager.LayoutParams.FLAG_FULLSCREEN` (0x400): hides the
/// status bar. Applied via `Window.setFlags` on the Java UI thread
/// (see [`apply_immersive_mode`]) — never via the NDK
/// `set_window_flags` call from the Rust thread (v0.2.0 crash).
const FLAG_FULLSCREEN: i32 = 0x400;

/// Hide the status bar and the navigation bar (M8.1, Android
/// only). Safe to call repeatedly; failures are logged, never
/// fatal — the app must not crash over UI chrome.
///
/// v0.2.1: EVERYTHING runs on the Java UI thread. v0.2.0 called
/// `AndroidApp::set_window_flags` — an NDK call that touches the
/// Activity's Window — directly from the Rust thread. Once the
/// window is attached (it is, by the time the app starts),
/// `Window.setFlags` reaches `ViewRootImpl`, which throws
/// `CalledFromWrongThreadException` off the UI thread; the
/// exception stays pending on the Rust thread and ART aborts the
/// process at the next JNI call — the v0.2.0 crash on launch
/// ("this app has a bug", before any frame). The status-bar flag
/// now goes through the same UI-thread JNI call as the
/// navigation-bar flags, so no window call ever runs on the Rust
/// thread.
#[cfg(target_os = "android")]
pub fn apply_immersive_mode() {
    // v0.2.2: diagnostic kill-switch — a file named
    // `dovahengine-no-immersive` in Downloads skips the JNI path
    // entirely (and says so in the log). The v0.2.1 crash turned
    // out not to be the JNI code (the message screen uses it and
    // runs clean), but the flag stays as a cheap way to rule it
    // out on the phone.
    if crate::startup_log::no_immersive_flag() {
        crate::startup_log::log("immersive mode skipped (no-immersive flag file present)");
        return;
    }
    let Some(app) = bevy::android::ANDROID_APP.get() else {
        crate::startup_log::log("immersive mode skipped (ANDROID_APP not set)");
        return;
    };
    // The closure runs on the Java UI thread via the activity's
    // main looper (async: queued, not blocking). android-activity
    // wraps the looper callback in `abort_on_panic`, so a panic
    // inside the closure would kill the process — `catch_unwind`
    // keeps a bug in immersive mode from ever crashing the app.
    // The closure gets its own clone: `run_on_java_main_thread`
    // borrows `app`, so the closure cannot move the same binding.
    let app_for_ui_thread = app.clone();
    app.run_on_java_main_thread(Box::new(move || {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            set_immersive_sticky(&app_for_ui_thread);
        }));
    }));
}

/// The JNI half of [`apply_immersive_mode`]: runs on the Java UI
/// thread. Calls `activity.getWindow().setFlags(FLAG_FULLSCREEN,
/// FLAG_FULLSCREEN)` (status bar — this replaces the v0.2.0 NDK
/// call that crashed) and `getWindow().getDecorView()`
/// `.setSystemUiVisibility(FLAGS)` (navigation bar, immersive
/// sticky).
///
/// Hardening (v0.2.1): jni-rs reports a thrown Java exception as
/// an error but leaves it pending — if it is never cleared, the
/// process aborts the next time the UI thread runs Java code. So
/// any pending exception is described (logcat) and cleared before
/// this returns, on the error path as well as the success path.
/// Null VM/activity/window/decor bail out with a log instead of
/// calling into a null object.
#[cfg(target_os = "android")]
fn set_immersive_sticky(app: &android_activity::AndroidApp) {
    use jni::{objects::JObject, JavaVM};
    let vm_ptr = app.vm_as_ptr();
    let activity_ptr = app.activity_as_ptr();
    if vm_ptr.is_null() || activity_ptr.is_null() {
        eprintln!("warning: immersive mode skipped (null VM or activity pointer)");
        return;
    }
    let result: Result<(), jni::errors::Error> = (|| {
        let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }?;
        let mut env = vm.attach_current_thread()?;
        // `activity_as_ptr` is the ANativeActivity's global
        // activity reference — wrapping it does not take ownership,
        // and it must not be deleted.
        let outcome = (|| {
            let activity = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };
            let window = env
                .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?
                .l()?;
            if window.is_null() {
                return Err(jni::errors::Error::NullPtr("getWindow() returned null"));
            }
            // Status bar: Window.setFlags(int flags, int mask).
            env.call_method(
                &window,
                "setFlags",
                "(II)V",
                &[FLAG_FULLSCREEN.into(), FLAG_FULLSCREEN.into()],
            )?;
            let decor = env
                .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
                .l()?;
            if decor.is_null() {
                return Err(jni::errors::Error::NullPtr("getDecorView() returned null"));
            }
            env.call_method(
                &decor,
                "setSystemUiVisibility",
                "(I)V",
                &[IMMERSIVE_UI_FLAGS.into()],
            )?;
            Ok(())
        })();
        // A pending Java exception must never escape to the looper:
        // describe it for logcat, then clear it.
        if let Ok(true) = env.exception_check() {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        outcome
    })();
    match result {
        Ok(()) => crate::startup_log::log("immersive mode applied"),
        Err(e) => {
            crate::startup_log::log(&format!("immersive mode failed: {e:?}"));
            eprintln!("warning: immersive mode failed: {e:?}");
        }
    }
}

/// Re-apply immersive mode whenever the window regains focus
/// (Android drops the system-UI flags on focus changes). Android
/// only; added to the main app and the message app.
#[cfg(target_os = "android")]
pub fn reapply_immersive_on_focus(mut events: MessageReader<WindowFocused>) {
    for event in events.read() {
        if event.focused {
            apply_immersive_mode();
        }
    }
}

/// The APK's package name (also the `Android/data/` folder name).
pub const PACKAGE_NAME: &str = if option_env!("DOVAH_MENU_TEST").is_some() {
    "com.dovahengine.menu040"
} else {
    "com.dovahengine.inntest"
};

/// Where [`find_esm`] looks, in order.
pub fn candidate_esm_paths() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/storage/emulated/0/Download").join(ESM_FILE_NAME),
        PathBuf::from("/sdcard/Download").join(ESM_FILE_NAME),
        PathBuf::from("/storage/emulated/0/Android/data")
            .join(PACKAGE_NAME)
            .join("files")
            .join(ESM_FILE_NAME),
        PathBuf::from("/data/data")
            .join(PACKAGE_NAME)
            .join("files")
            .join(ESM_FILE_NAME),
    ]
}

/// Outcome of [`find_esm`].
pub enum EsmSearch {
    /// The ESM exists and opens. `data_dir` is the folder it sits
    /// in — BSAs next to it resolve as the data folder.
    Found { esm: PathBuf, data_dir: PathBuf },
    /// No candidate path exists.
    NotFound { checked: Vec<PathBuf> },
    /// The file exists but cannot be opened (no file permission).
    ExistsButUnreadable { path: PathBuf },
}

/// Find a readable `Skyrim.esm` on the phone.
pub fn find_esm() -> EsmSearch {
    let checked = candidate_esm_paths();
    for path in &checked {
        if path.is_file() {
            match File::open(path) {
                Ok(_) => {
                    let data_dir = path
                        .parent()
                        .map(|p| p.to_path_buf())
                        .unwrap_or_else(|| PathBuf::from("/"));
                    return EsmSearch::Found {
                        esm: path.clone(),
                        data_dir,
                    };
                }
                Err(_) => {
                    return EsmSearch::ExistsButUnreadable { path: path.clone() };
                }
            }
        }
    }
    EsmSearch::NotFound { checked }
}

/// The persistent disk cache's directory (rev2 §1.5), resolved
/// in order: (1) JNI `getExternalCacheDir()` on Android, (2)
/// the hardcoded external-cache path, (3) the desktop temp dir.
/// The returned path INCLUDES the data-dir namespace
/// (`dovahcache-<xxhash64 of canonical data-dir path>/`), so a
/// different data dir gets a different cache directory and
/// stale entries can never leak across data dirs (§2.11.6).
/// Never Download (would orphan ~4 GB on uninstall).
pub fn disk_cache_dir(data_dir: &Path) -> PathBuf {
    let base = external_cache_dir().unwrap_or_else(|| {
        #[cfg(target_os = "android")]
        {
            PathBuf::from("/storage/emulated/0/Android/data")
                .join(PACKAGE_NAME)
                .join("cache")
        }
        #[cfg(not(target_os = "android"))]
        {
            std::env::temp_dir().join("dovahengine-diskcache")
        }
    });
    base.join(cache_namespace(data_dir))
}

/// The data-dir namespace (§2.11.6):
/// `dovahcache-<xxhash64 of the canonical data-dir path>`, 16
/// lowercase hex chars. The path is canonicalized when
/// possible (a symlinked data dir and its target share one
/// namespace); on canonicalization failure the path as given
/// is hashed (a namespace is still better than none).
pub fn cache_namespace(data_dir: &Path) -> String {
    let canonical = data_dir
        .canonicalize()
        .unwrap_or_else(|_| data_dir.to_path_buf());
    format!(
        "dovahcache-{:016x}",
        crate::diskcache::hash64(canonical.as_os_str().as_encoded_bytes())
    )
}

/// Step 1 of the §1.5 resolution: `Context.getExternalCacheDir()`
/// via JNI, on the calling thread (a plain Context method — no
/// View/Window involvement, so the UI thread is not required;
/// the v0.2.0 lesson was about Window calls specifically).
/// `None` on ANY failure (no ANDROID_APP, null VM/activity,
/// JNI error, null return, Java exception) — the caller falls
/// through to the hardcoded path. Wrapped in `catch_unwind`: a
/// JNI bug must never crash startup.
#[cfg(target_os = "android")]
fn external_cache_dir() -> Option<PathBuf> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        external_cache_dir_jni()
    }));
    result.ok().flatten()
}

/// The JNI call itself (Android only): the activity's
/// `getExternalCacheDir()`, then `File.getAbsolutePath()`.
/// Hardening (same as `exit_info::query_exit_info`): null
/// VM/activity/file/string bail out instead of calling into a
/// null object, and a pending Java exception is described
/// (logcat) and cleared before this returns, on the error path
/// as well as the success path.
#[cfg(target_os = "android")]
fn external_cache_dir_jni() -> Option<PathBuf> {
    use jni::{
        objects::{JObject, JString},
        JavaVM,
    };
    let app = bevy::android::ANDROID_APP.get()?;
    let vm_ptr = app.vm_as_ptr();
    let activity_ptr = app.activity_as_ptr();
    if vm_ptr.is_null() || activity_ptr.is_null() {
        return None;
    }
    let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let outcome = (|| -> Option<PathBuf> {
        let activity = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };
        let file = env
            .call_method(&activity, "getExternalCacheDir", "()Ljava/io/File;", &[])
            .ok()?
            .l()
            .ok()?;
        if file.is_null() {
            // No external storage mounted (or the app has no
            // external cache dir) — fall through to the
            // hardcoded path, which names the same directory.
            return None;
        }
        let path_obj = env
            .call_method(&file, "getAbsolutePath", "()Ljava/lang/String;", &[])
            .ok()?
            .l()
            .ok()?;
        if path_obj.is_null() {
            return None;
        }
        let java_str = JString::from(path_obj);
        // Bind the String first: `Some(...?.into())` as the
        // block's tail expression leaves a `?` temporary
        // borrowing `java_str` past the block's end (E0597).
        let text: String = env.get_string(&java_str).ok()?.into();
        Some(PathBuf::from(text))
    })();
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    outcome
}

/// Desktop has no external cache dir — step 1 does not apply.
#[cfg(not(target_os = "android"))]
fn external_cache_dir() -> Option<PathBuf> {
    None
}

/// The display's current refresh rate in Hz (frame-rate phase,
/// 2026-11-22): `Display.getRefreshRate()` via JNI, following
/// the `getExternalCacheDir` pattern (a plain Context/Window
/// call — no View involvement, so the UI thread is not
/// required; the v0.2.0 lesson was about Window calls that
/// reach ViewRootImpl). `None` on ANY failure — the caller
/// logs "unknown" instead of a number. Wrapped in
/// `catch_unwind`: a JNI bug must never crash startup.
///
/// This is the 120 fps gate: if the compositor runs at 60 Hz,
/// 120 fps is impossible regardless of frame time — so the
/// rate is logged at startup, not assumed. The rate is the
/// CURRENT rate (the S25 Ultra varies it by content), not the
/// panel's maximum.
///
/// Why JNI, not winit: Bevy 0.20's `Window` exposes no
/// monitor accessor (`current_monitor` does not exist), and
/// the monitor list lives in `WinitMonitors` (bevy_winit) —
/// the JNI call is one function and is the authoritative
/// Android answer.
#[cfg(target_os = "android")]
pub fn display_refresh_rate() -> Option<f32> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        display_refresh_rate_jni()
    }));
    result.ok().flatten()
}

/// The JNI call itself (Android only): the activity's
/// `getWindowManager().getDefaultDisplay().getRefreshRate()`.
/// Hardening (same as `external_cache_dir_jni`): null
/// VM/activity/window-manager/display bail out instead of
/// calling into a null object, and a pending Java exception
/// is described (logcat) and cleared before this returns, on
/// the error path as well as the success path.
/// `getDefaultDisplay()` is deprecated since API 30 but
/// still works — it is the one-call path to the rate.
#[cfg(target_os = "android")]
fn display_refresh_rate_jni() -> Option<f32> {
    use jni::{objects::JObject, JavaVM};
    let app = bevy::android::ANDROID_APP.get()?;
    let vm_ptr = app.vm_as_ptr();
    let activity_ptr = app.activity_as_ptr();
    if vm_ptr.is_null() || activity_ptr.is_null() {
        return None;
    }
    let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let outcome = (|| -> Option<f32> {
        let activity = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };
        let wm = env
            .call_method(
                &activity,
                "getWindowManager",
                "()Landroid/view/WindowManager;",
                &[],
            )
            .ok()?
            .l()
            .ok()?;
        if wm.is_null() {
            return None;
        }
        let display = env
            .call_method(&wm, "getDefaultDisplay", "()Landroid/view/Display;", &[])
            .ok()?
            .l()
            .ok()?;
        if display.is_null() {
            return None;
        }
        let rate = env
            .call_method(&display, "getRefreshRate", "()F", &[])
            .ok()?
            .f()
            .ok()?;
        // A 0 or negative rate is not a rate — treat it as
        // unknown rather than logging a bogus number.
        if rate > 0.0 {
            Some(rate)
        } else {
            None
        }
    })();
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    outcome
}

/// Desktop has no Android display — no refresh rate.
#[cfg(not(target_os = "android"))]
pub fn display_refresh_rate() -> Option<f32> {
    None
}

/// One graphics-memory reading (P1 A7). `estimate` is true when
/// the value came from the total-pss minus heaps fallback (the
/// "summary.graphics" key was absent on the device).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsMemory {
    pub kb: u64,
    pub estimate: bool,
}

/// Graphics memory in KiB (P1 A7): `android.os.Debug.getMemoryInfo()`
/// → `Debug.MemoryInfo.getMemoryStat("summary.graphics")` via JNI,
/// following the `display_refresh_rate` pattern (a plain call — no
/// View involvement, so the UI thread is not required; works from
/// worker threads too via `attach_current_thread`). `None` on ANY
/// failure. Wrapped in `catch_unwind`: a JNI bug must never crash
/// the transition.
///
/// The value is the process's graphics (GPU-side) memory as the
/// kernel accounts it — the one number the engine's own RSS
/// samples cannot see (Order 4: wgpu exposes no GPU memory
/// query). UNVERIFIED on the S25 Ultra: Samsung's
/// `summary.graphics` stat key is not confirmed — if the phone
/// log shows no `gfx` segment, the key differs on this build.
///
/// Fallback: when "summary.graphics" is absent, returns
/// total-pss − java-heap − native-heap as an APPROXIMATE graphics
/// figure (`estimate: true`).
#[cfg(target_os = "android")]
pub fn graphics_memory() -> Option<GraphicsMemory> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        graphics_memory_jni()
    }));
    result.ok().flatten()
}

/// The JNI call itself (Android only). Hardening (same as
/// `display_refresh_rate_jni`): a null VM bails out, and a
/// pending Java exception is described (logcat) and cleared
/// before this returns, on the error path as well as the
/// success path.
#[cfg(target_os = "android")]
fn graphics_memory_jni() -> Option<GraphicsMemory> {
    use jni::JavaVM;
    let app = bevy::android::ANDROID_APP.get()?;
    let vm_ptr = app.vm_as_ptr();
    if vm_ptr.is_null() {
        return None;
    }
    let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let outcome = (|| -> Option<GraphicsMemory> {
        // Debug.getMemoryInfo() is a STATIC method on
        // android.os.Debug returning Debug.MemoryInfo (API 23+;
        // our min SDK is 26).
        let info = env
            .call_static_method(
                "android/os/Debug",
                "getMemoryInfo",
                "()Landroid/os/Debug$MemoryInfo;",
                &[],
            )
            .ok()?
            .l()
            .ok()?;
        if info.is_null() {
            return None;
        }
        if let Some(gfx) = memory_stat(&mut env, &info, "summary.graphics") {
            return Some(GraphicsMemory {
                kb: gfx,
                estimate: false,
            });
        }
        // Fallback: total-pss − java-heap − native-heap.
        let total = memory_stat(&mut env, &info, "summary.total-pss")?;
        let java = memory_stat(&mut env, &info, "summary.java-heap").unwrap_or(0);
        let native = memory_stat(&mut env, &info, "summary.native-heap").unwrap_or(0);
        Some(GraphicsMemory {
            kb: total.saturating_sub(java).saturating_sub(native),
            estimate: true,
        })
    })();
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    outcome
}

/// One `Debug.MemoryInfo.getMemoryStat(key)` read (Android only):
/// the value is a String in KB, or null when the key is absent.
/// `None` on any failure (null, non-numeric, JNI error).
#[cfg(target_os = "android")]
fn memory_stat(
    env: &mut jni::JNIEnv,
    info: &jni::objects::JObject,
    key: &str,
) -> Option<u64> {
    use jni::objects::{JString, JValue};
    let jkey = env.new_string(key).ok()?;
    let value = env
        .call_method(
            info,
            "getMemoryStat",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&jkey)],
        )
        .ok()?
        .l()
        .ok()?;
    if value.is_null() {
        return None;
    }
    let java_str = JString::from(value);
    let text: String = env.get_string(&java_str).ok()?.into();
    text.trim().parse::<u64>().ok()
}

/// Desktop has no Android Debug.MemoryInfo — no graphics reading.
#[cfg(not(target_os = "android"))]
pub fn graphics_memory() -> Option<GraphicsMemory> {
    None
}

/// One display mode, as read from `Display.Mode` via JNI.
/// Plain data so the 120 Hz pick is a pure, unit-tested
/// function — the JNI half just fills these in.
#[cfg(any(test, target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq)]
struct DisplayMode {
    mode_id: i32,
    refresh_rate: f32,
    width: i32,
    height: i32,
}

/// The refresh rate we ask the display for (frame-rate
/// phase, 2026-11-22): the S25 Ultra panel runs at 120 Hz,
/// and 120 fps is impossible at any lower rate — the v0.4.24
/// phone log showed `refresh_rate=60.0 Hz`, which closed
/// the gate until the app requests a 120 Hz mode.
const TARGET_REFRESH_RATE_HZ: f32 = 120.0;

/// A mode counts as 120 Hz if its reported rate is within
/// half a hertz — modes report exact values (120.0) in
/// practice, but float equality on a device-reported rate
/// is a needless risk.
const REFRESH_RATE_TOLERANCE_HZ: f32 = 0.5;

/// Whether a reported rate is a 120 Hz rate (pure —
/// unit-tested).
#[cfg(any(test, target_os = "android"))]
fn is_120hz(rate: f32) -> bool {
    (rate - TARGET_REFRESH_RATE_HZ).abs() <= REFRESH_RATE_TOLERANCE_HZ
}

/// Pick the 120 Hz mode from the display's supported modes
/// (pure — unit-tested). Among 120 Hz modes, prefer the one
/// matching the current mode's physical size, so the request
/// changes the rate and nothing else (no resolution switch);
/// if none matches, take the largest 120 Hz mode. `None`
/// when no 120 Hz mode exists — the caller logs that plainly
/// and the app continues at the current rate.
#[cfg(any(test, target_os = "android"))]
fn pick_120hz_mode(
    modes: &[DisplayMode],
    current: Option<DisplayMode>,
) -> Option<DisplayMode> {
    let hz120: Vec<DisplayMode> = modes
        .iter()
        .copied()
        .filter(|m| is_120hz(m.refresh_rate))
        .collect();
    if hz120.is_empty() {
        return None;
    }
    if let Some(cur) = current {
        if let Some(m) = hz120
            .iter()
            .find(|m| m.width == cur.width && m.height == cur.height)
        {
            return Some(*m);
        }
    }
    // No size match: the largest 120 Hz mode (deterministic
    // for a given mode order — `max_by_key` keeps the last
    // on ties).
    hz120
        .into_iter()
        .max_by_key(|m| (m.width as i64) * (m.height as i64))
}

/// Set when the 120 Hz request was queued (frame-rate
/// phase): the delayed re-read system only logs when a
/// request was actually made, so
/// `refresh_rate_after_request` never appears in a log
/// where no request happened.
#[cfg(target_os = "android")]
static REFRESH_RATE_REQUESTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Request the 120 Hz display mode (frame-rate phase,
/// 2026-11-22). Android only; desktop is a no-op stub
/// below. Never fails startup: every failure path logs
/// plainly and the app continues at the current rate.
///
/// API CHOICE — `WindowManager.LayoutParams
/// .preferredDisplayModeId` (API 23+), set on the window
/// attributes on the Java UI thread:
/// - It covers our whole range (min SDK 26, target SDK
///   34) with no version guard.
/// - It is a direct mode request by ID (from
///   `getSupportedModes`), so the log names the exact mode
///   requested (id + size + Hz) and the delayed re-read
///   proves whether it took effect.
/// - The threading problem has an established in-tree
///   solution: `run_on_java_main_thread`, the exact
///   pattern `apply_immersive_mode` uses for Window calls
///   (the v0.2.0 lesson — Window calls reach ViewRootImpl
///   once the window is attached and throw
///   `CalledFromWrongThreadException` off the UI thread).
/// - It is the documented Android pattern for this
///   ("Support different refresh rates").
/// NOT `Surface.setFrameRate` (API 30+): it needs a
/// runtime version guard for min SDK 26, a Surface /
/// ANativeWindow handle (more plumbing — the Java Surface
/// is not directly reachable from NativeActivity, and the
/// NDK symbol is API 30, so a weak-symbol/dlsym dance
/// against our API 26 headers), and it is a hint rather
/// than a mode request — the log could not name a mode ID.
/// If `preferredDisplayModeId` ever proves not to take
/// effect on the phone (the re-read says so), setFrameRate
/// is the fallback to try — not a co-implementation: two
/// mechanisms would confound the phone-log verdict.
///
/// Flow: enumerate the modes on the Rust thread (Display
/// method calls — no View involvement, same as
/// `display_refresh_rate`), then queue the window-attribute
/// change on the UI thread. The request is async — the
/// proof is the delayed re-read system
/// (`log_refresh_rate_after_request`), not this call.
#[cfg(target_os = "android")]
pub fn request_high_refresh_rate() {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        request_high_refresh_rate_inner()
    }));
    if result.is_err() {
        crate::startup_log::log(
            "display: 120 Hz request aborted (panic in JNI path — continuing at current rate)",
        );
    }
}

/// Desktop has no Android display — no refresh-rate request.
#[cfg(not(target_os = "android"))]
pub fn request_high_refresh_rate() {}

/// The orchestration half of [`request_high_refresh_rate`]:
/// enumerate the modes, pick the 120 Hz one, queue the
/// window-attribute change on the UI thread. Logs every
/// outcome; returns nothing — the caller has nothing to do
/// with a failure except continue at the current rate.
#[cfg(target_os = "android")]
fn request_high_refresh_rate_inner() {
    let Some(app) = bevy::android::ANDROID_APP.get() else {
        crate::startup_log::log("display: 120 Hz request skipped (ANDROID_APP not set)");
        return;
    };
    let (current, modes) = display_modes_jni();
    if modes.is_empty() {
        crate::startup_log::log(
            "display: supported modes unknown (JNI failed) — continuing at current rate",
        );
        return;
    }
    let list: Vec<String> = modes
        .iter()
        .map(|m| {
            format!(
                "id={} {}x{}@{:.1}Hz",
                m.mode_id, m.width, m.height, m.refresh_rate
            )
        })
        .collect();
    crate::startup_log::log(&format!("display: supported modes: {}", list.join(", ")));
    if let Some(cur) = current {
        crate::startup_log::log(&format!(
            "display: current mode id={} {}x{}@{:.1}Hz",
            cur.mode_id, cur.width, cur.height, cur.refresh_rate
        ));
        if is_120hz(cur.refresh_rate) {
            crate::startup_log::log("display: already at 120 Hz — no request needed");
            return;
        }
    }
    let Some(mode) = pick_120hz_mode(&modes, current) else {
        crate::startup_log::log("display: no 120 Hz mode on this device — continuing at current rate");
        return;
    };
    // Queue the window-attribute change on the Java UI
    // thread (same pattern as apply_immersive_mode). The
    // closure gets its own clone: `run_on_java_main_thread`
    // borrows `app`, so the closure cannot move the same
    // binding. The mode id + size ride as plain values.
    let app_for_ui_thread = app.clone();
    let (mode_id, width, height, rate) =
        (mode.mode_id, mode.width, mode.height, mode.refresh_rate);
    app.run_on_java_main_thread(Box::new(move || {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            set_preferred_display_mode(&app_for_ui_thread, mode_id, width, height, rate);
        }));
    }));
    REFRESH_RATE_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::startup_log::log(&format!(
        "display: requesting 120 Hz mode id={mode_id} ({width}x{height} @ {rate:.1} Hz)"
    ));
}

/// Read the display's current mode + supported modes via
/// JNI (Android only): `getWindowManager()
/// .getDefaultDisplay().getMode()` / `.getSupportedModes()`
/// (both API 23+, so safe for min SDK 26). Returns
/// `(current, supported)`; either side is empty/None on ANY
/// failure — the caller logs the gap and continues at the
/// current rate. Rust-thread safe: Display method calls, no
/// View involvement (same as `display_refresh_rate`).
/// A single unreadable mode is skipped, not fatal — the
/// rest of the list still stands.
#[cfg(target_os = "android")]
fn display_modes_jni() -> (Option<DisplayMode>, Vec<DisplayMode>) {
    use jni::{objects::JObject, objects::JObjectArray, JavaVM};
    let app = match bevy::android::ANDROID_APP.get() {
        Some(app) => app,
        None => return (None, Vec::new()),
    };
    let vm_ptr = app.vm_as_ptr();
    let activity_ptr = app.activity_as_ptr();
    if vm_ptr.is_null() || activity_ptr.is_null() {
        return (None, Vec::new());
    }
    let vm = match unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) } {
        Ok(vm) => vm,
        Err(_) => return (None, Vec::new()),
    };
    let mut env = match vm.attach_current_thread() {
        Ok(env) => env,
        Err(_) => return (None, Vec::new()),
    };
    let outcome = (|| -> (Option<DisplayMode>, Vec<DisplayMode>) {
        let activity = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };
        let wm = match env
            .call_method(
                &activity,
                "getWindowManager",
                "()Landroid/view/WindowManager;",
                &[],
            )
            .ok()
            .and_then(|v| v.l().ok())
        {
            Some(wm) if !wm.is_null() => wm,
            _ => return (None, Vec::new()),
        };
        let display = match env
            .call_method(&wm, "getDefaultDisplay", "()Landroid/view/Display;", &[])
            .ok()
            .and_then(|v| v.l().ok())
        {
            Some(display) if !display.is_null() => display,
            _ => return (None, Vec::new()),
        };
        let current = env
            .call_method(&display, "getMode", "()Landroid/view/Display$Mode;", &[])
            .ok()
            .and_then(|v| v.l().ok())
            .filter(|mode| !mode.is_null())
            .and_then(|mode| display_mode_from_java(&mut env, &mode));
        let supported = env
            .call_method(
                &display,
                "getSupportedModes",
                "()[Landroid/view/Display$Mode;",
                &[],
            )
            .ok()
            .and_then(|v| v.l().ok())
            .filter(|arr| !arr.is_null())
            .map(|arr| {
                let arr = JObjectArray::from(arr);
                let len = env.get_array_length(&arr).unwrap_or(0);
                (0..len)
                    .filter_map(|i| {
                        env.get_object_array_element(&arr, i)
                            .ok()
                            .filter(|mode| !mode.is_null())
                            .and_then(|mode| display_mode_from_java(&mut env, &mode))
                    })
                    .collect()
            })
            .unwrap_or_default();
        (current, supported)
    })();
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    outcome
}

/// Read one `Display.Mode` object's fields via JNI (Android
/// only): `getModeId()` / `getRefreshRate()` /
/// `getPhysicalWidth()` / `getPhysicalHeight()` (all API
/// 23+). `None` on ANY failure — the caller skips that
/// mode.
#[cfg(target_os = "android")]
fn display_mode_from_java(
    env: &mut jni::JNIEnv,
    mode: &jni::objects::JObject,
) -> Option<DisplayMode> {
    let mode_id = env
        .call_method(mode, "getModeId", "()I", &[])
        .ok()?
        .i()
        .ok()?;
    let refresh_rate = env
        .call_method(mode, "getRefreshRate", "()F", &[])
        .ok()?
        .f()
        .ok()?;
    let width = env
        .call_method(mode, "getPhysicalWidth", "()I", &[])
        .ok()?
        .i()
        .ok()?;
    let height = env
        .call_method(mode, "getPhysicalHeight", "()I", &[])
        .ok()?
        .i()
        .ok()?;
    Some(DisplayMode {
        mode_id,
        refresh_rate,
        width,
        height,
    })
}

/// The JNI half of the 120 Hz request: runs on the Java UI
/// thread. `activity.getWindow().getAttributes()`, set the
/// `preferredDisplayModeId` field, `setAttributes` — the
/// documented pattern (the `attributes` property setter in
/// the Android guide does exactly this). The new mode takes
/// effect at the window's next relayout, so the proof is
/// the delayed re-read, not this call.
///
/// Hardening (same as `set_immersive_sticky`): null
/// VM/activity/window/params bail out with a log instead of
/// calling into a null object, and a pending Java exception
/// is described (logcat) and cleared before this returns, on
/// the error path as well as the success path.
#[cfg(target_os = "android")]
fn set_preferred_display_mode(
    app: &android_activity::AndroidApp,
    mode_id: i32,
    width: i32,
    height: i32,
    rate: f32,
) {
    use jni::{objects::JObject, JavaVM};
    let vm_ptr = app.vm_as_ptr();
    let activity_ptr = app.activity_as_ptr();
    if vm_ptr.is_null() || activity_ptr.is_null() {
        crate::startup_log::log("display: 120 Hz request failed (null VM or activity pointer)");
        return;
    }
    let result: Result<i32, jni::errors::Error> = (|| {
        let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }?;
        let mut env = vm.attach_current_thread()?;
        let outcome = (|| -> Result<i32, jni::errors::Error> {
            let activity = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };
            let window = env
                .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?
                .l()?;
            if window.is_null() {
                return Err(jni::errors::Error::NullPtr("getWindow() returned null"));
            }
            let params = env
                .call_method(
                    &window,
                    "getAttributes",
                    "()Landroid/view/WindowManager$LayoutParams;",
                    &[],
                )?
                .l()?;
            if params.is_null() {
                return Err(jni::errors::Error::NullPtr(
                    "getAttributes() returned null",
                ));
            }
            let old = env
                .get_field(&params, "preferredDisplayModeId", "I")?
                .i()?;
            env.set_field(&params, "preferredDisplayModeId", "I", mode_id.into())?;
            env.call_method(
                &window,
                "setAttributes",
                "(Landroid/view/WindowManager$LayoutParams;)V",
                &[(&params).into()],
            )?;
            Ok(old)
        })();
        // A pending Java exception must never escape to the
        // looper: describe it for logcat, then clear it.
        if let Ok(true) = env.exception_check() {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        outcome
    })();
    match result {
        Ok(old) => crate::startup_log::log(&format!(
            "display: 120 Hz mode applied (preferredDisplayModeId {old} -> {mode_id}, {width}x{height} @ {rate:.1} Hz)"
        )),
        Err(e) => {
            crate::startup_log::log(&format!("display: 120 Hz request failed: {e:?}"));
            eprintln!("warning: 120 Hz request failed: {e:?}");
        }
    }
}

/// One-shot re-read of the display refresh rate ~2 s after
/// startup (frame-rate phase, Android only): the 120 Hz mode
/// request is queued async on the UI thread and the display
/// switch itself takes a frame or two, so a re-read at
/// startup would still show the old rate. This is the proof
/// line — 120.0 means the request took effect, 60.0 means it
/// did not. Silent when no request was queued (the
/// `REFRESH_RATE_REQUESTED` gate), so the line never appears
/// in a log where no request happened.
#[cfg(target_os = "android")]
pub fn log_refresh_rate_after_request(
    mut fired: Local<bool>,
    mut elapsed: Local<f32>,
    time: Res<bevy::time::Time>,
) {
    if *fired || !REFRESH_RATE_REQUESTED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    *elapsed += time.delta_secs();
    if *elapsed < 2.0 {
        return;
    }
    *fired = true;
    match display_refresh_rate() {
        Some(hz) => crate::startup_log::log(&format!(
            "display: refresh_rate_after_request={hz:.1} Hz"
        )),
        None => crate::startup_log::log(
            "display: refresh_rate_after_request=unknown (JNI failed)",
        ),
    }
}

/// Why the message screen is showing.
#[derive(Resource)]
pub enum MissingReason {
    NotFound { checked: Vec<PathBuf> },
    Unreadable { path: PathBuf },
}

impl MissingReason {
    fn title(&self) -> &'static str {
        match self {
            MissingReason::NotFound { .. } => "Skyrim.esm not found",
            MissingReason::Unreadable { .. } => "Skyrim.esm cannot be read",
        }
    }

    fn body(&self) -> String {
        match self {
            MissingReason::NotFound { checked } => {
                let mut text = String::from(
                    "Dovahengine needs your Skyrim data files to load the \
                     inn. The main file is not on this phone yet.\n\n\
                     1. Open Google Drive and download these files to this \
                     phone (they land in Downloads):\n",
                );
                for (name, size) in DOWNLOADS_FILES {
                    text.push_str(&format!("   - {name} ({size})\n"));
                }
                text.push_str(&format!(
                    "   Total: {DOWNLOADS_TOTAL}, so use Wi-Fi.\n\n\
                     2. Allow file access: Settings > Apps > Dovahengine \
                     Inn Test > Permissions > Files and media > \
                     Allow management of all files.\n\n\
                     3. Reopen this app.\n\n\
                     Looked for Skyrim.esm at:\n",
                ));
                for path in checked {
                    text.push_str(&format!("- {}\n", path.display()));
                }
                text
            }
            MissingReason::Unreadable { path } => format!(
                "Found Skyrim.esm, but the app cannot read it.\n\n\
                 Allow file access: Settings > Apps > Dovahengine Inn Test \
                 > Permissions > Files and media > \
                 Allow management of all files.\n\n\
                 Then reopen this app.\n\n\
                 File: {}",
                path.display()
            ),
        }
    }
}

/// Run a minimal Bevy app that shows the message screen and nothing
/// else. Blocks until the app exits.
pub fn run_message_app(reason: MissingReason) {
    // Fullscreen even on the message screen (M8.1).
    #[cfg(target_os = "android")]
    apply_immersive_mode();
    crate::startup_log::log("message app: app.run() starting");
    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb(0.05, 0.05, 0.07)))
        .insert_resource(reason)
        .add_plugins(bevy::DefaultPlugins)
        .add_systems(Startup, spawn_message_ui)
        // v0.2.2: first-frame marker (same as the main app).
        .add_systems(Update, crate::log_frame_tick_system);
    #[cfg(target_os = "android")]
    app.add_systems(Update, reapply_immersive_on_focus);
    app.run();
}

fn spawn_message_ui(mut commands: Commands, reason: Res<MissingReason>) {
    commands.spawn(bevy::camera::Camera2d);
    commands
        .spawn(Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::FlexStart,
            padding: bevy::ui::UiRect::all(Val::Px(48.0)),
            ..Default::default()
        })
        .with_children(|parent| {
            parent.spawn((
                Text::new("Dovahengine — Inn Test"),
                TextFont {
                    font_size: FontSize::Px(34.0),
                    ..Default::default()
                },
                TextColor(Color::srgb(0.85, 0.75, 0.45)),
            ));
            parent.spawn((
                Text::new(reason.title()),
                TextFont {
                    font_size: FontSize::Px(28.0),
                    ..Default::default()
                },
                TextColor(Color::WHITE),
                Node {
                    margin: bevy::ui::UiRect::top(Val::Px(24.0)),
                    ..Default::default()
                },
            ));
            parent.spawn((
                Text::new(reason.body()),
                TextFont {
                    font_size: FontSize::Px(22.0),
                    ..Default::default()
                },
                TextColor(Color::srgb(0.85, 0.85, 0.85)),
                Node {
                    width: Val::Percent(92.0),
                    margin: bevy::ui::UiRect::top(Val::Px(16.0)),
                    position_type: PositionType::Relative,
                    ..Default::default()
                },
            ));
            // v0.2.2: crash viewer — when a previous run left a
            // log behind, show its tail on the message screen so
            // the last thing the app did is visible without
            // opening the file. The full log is in Downloads as
            // `dovahengine-startup-prev.log`.
            if let Some(tail) = crate::startup_log::prev_log_tail(8) {
                parent.spawn((
                    Text::new(format!(
                        "\nLast run ended here (full log: Downloads/dovahengine-startup-prev.log):\n{tail}"
                    )),
                    TextFont {
                        font_size: FontSize::Px(18.0),
                        ..Default::default()
                    },
                    TextColor(Color::srgb(0.95, 0.75, 0.55)),
                    Node {
                        width: Val::Percent(92.0),
                        margin: bevy::ui::UiRect::top(Val::Px(16.0)),
                        position_type: PositionType::Relative,
                        ..Default::default()
                    },
                ));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_all_point_at_the_esm() {
        let paths = candidate_esm_paths();
        assert!(!paths.is_empty());
        for path in &paths {
            assert_eq!(path.file_name().unwrap().to_str().unwrap(), ESM_FILE_NAME);
        }
    }

    /// P1 A7: the desktop stub returns None (the Android path is
    /// UNVERIFIED on the S25 Ultra — the phone log decides).
    #[cfg(not(target_os = "android"))]
    #[test]
    fn graphics_memory_returns_none_on_desktop() {
        assert_eq!(graphics_memory(), None);
    }

    #[test]
    fn downloads_is_first() {
        let paths = candidate_esm_paths();
        assert!(paths[0].starts_with("/storage/emulated/0/Download"));
    }

    #[test]
    fn immersive_flags_are_the_android_constants() {
        // SYSTEM_UI_FLAG_IMMERSIVE_STICKY (0x1000) | FULLSCREEN
        // (0x4) | HIDE_NAVIGATION (0x2) | LAYOUT_STABLE (0x100) |
        // LAYOUT_HIDE_NAVIGATION (0x200) | LAYOUT_FULLSCREEN
        // (0x400) — a wrong bit here silently shows a bar, so pin
        // the value.
        assert_eq!(
            IMMERSIVE_UI_FLAGS,
            0x1000 | 0x4 | 0x2 | 0x100 | 0x200 | 0x400
        );
        assert_eq!(IMMERSIVE_UI_FLAGS, 0x1706);
        // WindowManager.LayoutParams.FLAG_FULLSCREEN.
        assert_eq!(FLAG_FULLSCREEN, 0x400);
    }

    #[test]
    fn disk_cache_namespace_is_stable_and_data_dir_scoped() {
        // Same data dir → same namespace; a different data dir
        // → a different namespace (§2.11.6). The format is
        // `dovahcache-<16 lowercase hex>`.
        let a = PathBuf::from("/data/dir-a");
        let b = PathBuf::from("/data/dir-b");
        let ns_a = cache_namespace(&a);
        assert_eq!(ns_a, cache_namespace(&a), "deterministic");
        assert_ne!(ns_a, cache_namespace(&b), "data-dir scoped");
        assert!(ns_a.starts_with("dovahcache-"), "{ns_a}");
        assert_eq!(ns_a.len(), "dovahcache-".len() + 16, "{ns_a}");
        assert!(ns_a["dovahcache-".len()..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn display_refresh_rate_is_none_on_desktop() {
        // No Android display on desktop — the JNI call does
        // not exist here, so the rate is unknown (never a
        // faked number).
        assert_eq!(display_refresh_rate(), None);
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn disk_cache_dir_is_namespaced_under_desktop_temp() {
        let data_dir = PathBuf::from("/data/dir-a");
        let dir = disk_cache_dir(&data_dir);
        assert!(dir.starts_with(std::env::temp_dir().join("dovahengine-diskcache")));
        assert_eq!(
            dir.file_name().unwrap().to_str().unwrap(),
            cache_namespace(&data_dir)
        );
    }

    fn mode(id: i32, rate: f32, width: i32, height: i32) -> DisplayMode {
        DisplayMode {
            mode_id: id,
            refresh_rate: rate,
            width,
            height,
        }
    }

    #[test]
    fn is_120hz_tolerance() {
        assert!(is_120hz(120.0));
        assert!(is_120hz(119.5));
        assert!(is_120hz(120.5));
        assert!(!is_120hz(119.4));
        assert!(!is_120hz(120.6));
        assert!(!is_120hz(60.0));
        assert!(!is_120hz(90.0));
    }

    #[test]
    fn pick_120hz_mode_picks_the_120hz_mode() {
        let modes = vec![
            mode(1, 60.0, 1440, 3120),
            mode(2, 120.0, 1440, 3120),
            mode(3, 90.0, 1440, 3120),
        ];
        assert_eq!(
            pick_120hz_mode(&modes, None),
            Some(mode(2, 120.0, 1440, 3120))
        );
    }

    #[test]
    fn pick_120hz_mode_returns_none_without_120hz() {
        let modes = vec![mode(1, 60.0, 1440, 3120), mode(3, 90.0, 1440, 3120)];
        assert_eq!(pick_120hz_mode(&modes, None), None);
        assert_eq!(pick_120hz_mode(&[], None), None);
    }

    #[test]
    fn pick_120hz_mode_prefers_current_size() {
        // Two 120 Hz modes: the one matching the current
        // mode's physical size wins, so the request changes
        // the rate and nothing else (no resolution switch).
        let modes = vec![
            mode(2, 120.0, 1080, 2400),
            mode(3, 120.0, 1440, 3120),
        ];
        let current = mode(1, 60.0, 1440, 3120);
        assert_eq!(
            pick_120hz_mode(&modes, Some(current)),
            Some(mode(3, 120.0, 1440, 3120))
        );
    }

    #[test]
    fn pick_120hz_mode_falls_back_to_largest_without_size_match() {
        // No 120 Hz mode matches the current size: take the
        // largest 120 Hz mode.
        let modes = vec![
            mode(2, 120.0, 1080, 2400),
            mode(3, 120.0, 1440, 3120),
        ];
        let current = mode(1, 60.0, 720, 1560);
        assert_eq!(
            pick_120hz_mode(&modes, Some(current)),
            Some(mode(3, 120.0, 1440, 3120))
        );
    }

    #[test]
    fn pick_120hz_mode_tolerates_reported_rate_wobble() {
        // 119.9 counts as 120 Hz; 119.0 does not.
        let modes = vec![mode(2, 119.9, 1440, 3120)];
        assert_eq!(
            pick_120hz_mode(&modes, None),
            Some(mode(2, 119.9, 1440, 3120))
        );
        let modes = vec![mode(2, 119.0, 1440, 3120)];
        assert_eq!(pick_120hz_mode(&modes, None), None);
    }
}
