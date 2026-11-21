//! Previous-run termination reasons via `ApplicationExitInfo`
//! (Order 2, GPT review 2026-11-20).
//!
//! The six silent deaths of 2026-11-20 left no panic, no signal and
//! no tombstone in the engine log, so the engine cannot say why the
//! process died — but Android can. Since API 30,
//! `ActivityManager.getHistoricalProcessExitReasons()` returns an
//! `ApplicationExitInfo` per past death of the package, most
//! recent first, with the reason code, exit status, description,
//! RSS/PSS (kB, last sample before death — not exact at death),
//! and timestamp (ms since epoch). This module queries it on
//! startup, logs the records write-through, and preserves them to
//! a durable file next to the startup log, so the previous run's
//! cause survives even if the new session also dies.
//!
//! Reason codes — verified, not guessed: 0–16 from the Android SDK
//! on this machine (`javap -constants` on
//! `platforms/android-34/android.jar`, the SDK the APK builds
//! against); 17–18 from developer.android.com (API 35+/36, not in
//! the android-34 stubs, but valid on the Android 17 device).
//!
//! `isLowMemoryKillReportSupported` is a STATIC method on
//! `ActivityManager` (not on `ApplicationExitInfo`) — verified
//! via developer.android.com and the AOSP CTS test
//! (`ActivityManagerAppExitInfoTest.testLmkdKill`). It matters
//! for interpretation: when the report is NOT supported, an lmkd
//! kill appears as `REASON_SIGNALED` with status SIGKILL (9),
//! indistinguishable from any other SIGKILL. When it IS
//! supported, a real lmkd kill appears as `REASON_LOW_MEMORY`
//! and a SIGKILL means something else killed the process. The
//! [`interpret`] helper encodes exactly that.
//!
//! Threading (v0.2.0 lesson): ALL JNI runs on the Java UI thread
//! via `run_on_java_main_thread`, never on the game thread — the
//! same pattern as `android::apply_immersive_mode`. The query is
//! async: the result lands in the log when the looper runs it
//! (normally within the first second). If the new session dies
//! before the closure runs, the record is still there for the
//! NEXT launch (up to 5 records are queried).
//!
//! Phone-gated: the live path only runs on Android. Desktop
//! compiles and runs without JNI (the collection is a logged
//! no-op); only the pure mapping/formatting is unit-tested here.

#[cfg(any(test, target_os = "android"))]
use std::path::Path;
#[cfg(target_os = "android")]
use std::path::PathBuf;

/// How many past exit records to query (most recent first).
/// Android-only: the query is JNI.
#[cfg(target_os = "android")]
const MAX_RECORDS: i32 = 5;

/// File the query result is preserved to, next to the startup log.
/// Overwritten on every launch with the latest history.
//
// The pure query/formatting items below exist only where they
// are used: on Android (the live JNI path) and in test builds
// (the unit tests). A desktop non-test build would otherwise
// warn them all as dead code — the desktop collection is a
// logged no-op with nothing to format or preserve.
#[cfg(any(test, target_os = "android"))]
pub const EXIT_INFO_FILE_NAME: &str = "dovahengine-exit-info.log";

/// One `ApplicationExitInfo` record, as captured on the Java UI
/// thread. RSS/PSS are kB (last sample before death, per the
/// Android docs — NOT the exact value at death); the timestamp is
/// ms since the epoch.
#[cfg(any(test, target_os = "android"))]
#[derive(Debug, Clone, PartialEq)]
pub struct ExitRecord {
    pub reason: i32,
    pub status: i32,
    pub description: Option<String>,
    pub rss_kb: i64,
    pub pss_kb: i64,
    pub timestamp_ms: i64,
    pub pid: i32,
    pub process_name: Option<String>,
}

/// The query result: whether this device reports lmkd kills as
/// `REASON_LOW_MEMORY`, plus the records, most recent first.
#[cfg(any(test, target_os = "android"))]
#[derive(Debug, Clone, PartialEq)]
pub struct ExitQuery {
    pub low_memory_kill_report_supported: bool,
    pub records: Vec<ExitRecord>,
}

/// The `REASON_*` name for a reason code. Pure — unit-tested
/// against the SDK-verified values (see the module docs).
/// Unknown codes (a future Android release) map to `UNKNOWN`;
/// the formatted line always carries the numeric code too, so
/// nothing is lost.
#[cfg(any(test, target_os = "android"))]
pub fn reason_name(reason: i32) -> &'static str {
    match reason {
        0 => "UNKNOWN",
        1 => "EXIT_SELF",
        2 => "SIGNALED",
        3 => "LOW_MEMORY",
        4 => "CRASH",
        5 => "CRASH_NATIVE",
        6 => "ANR",
        7 => "INITIALIZATION_FAILURE",
        8 => "PERMISSION_CHANGE",
        9 => "EXCESSIVE_RESOURCE_USAGE",
        10 => "USER_REQUESTED",
        11 => "USER_STOPPED",
        12 => "DEPENDENCY_DIED",
        13 => "OTHER",
        14 => "FREEZER",
        15 => "PACKAGE_STATE_CHANGE",
        16 => "PACKAGE_UPDATED",
        17 => "MEMORY_LIMITER",
        18 => "ANOMALY",
        _ => "UNKNOWN",
    }
}

/// What a record MEANS, given whether the device reports lmkd
/// kills. Pure — unit-tested. `None` = no interpretation offered
/// (the record speaks for itself).
///
/// The important case is `SIGNALED` + status 9 (SIGKILL): with
/// LMKD reporting supported, that is NOT the low-memory killer
/// (the system would have said `LOW_MEMORY`); without it, an
/// lmkd kill looks exactly like this and cannot be told apart
/// from another SIGKILL (AOSP CTS `testLmkdKill`).
#[cfg(any(test, target_os = "android"))]
pub fn interpret(record: &ExitRecord, lmkd_report_supported: bool) -> Option<&'static str> {
    match record.reason {
        3 => Some("system-reported low-memory kill"),
        2 if record.status == 9 && lmkd_report_supported => {
            Some("SIGKILL, not the low-memory killer (the system would have reported LOW_MEMORY)")
        }
        2 if record.status == 9 => Some(
            "SIGKILL; LMKD reporting unsupported on this device — an lmkd kill would look exactly like this",
        ),
        2 => Some("killed by signal (status = signal number)"),
        5 => Some("native crash (a tombstone may exist)"),
        4 => Some("unhandled Java exception"),
        6 => Some("ANR kill"),
        1 => Some("process exited itself"),
        10 => Some("user force-stop / removed from Recents"),
        17 => Some("system memory-limiter kill"),
        _ => None,
    }
}

/// Descriptions are system-supplied free text: strip newlines and
/// control characters (one log line per record) and cap the
/// length so one record cannot flood the log.
#[cfg(any(test, target_os = "android"))]
fn sanitize_description(desc: &str) -> String {
    let cleaned: String = desc
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned.chars().take(200).collect()
}

/// Format one record as a single log line. Pure — unit-tested.
/// `index` is the record's position in the most-recent-first
/// list (0 = the previous run's death).
#[cfg(any(test, target_os = "android"))]
pub fn format_exit_record(record: &ExitRecord, index: usize) -> String {
    let desc = record
        .description
        .as_deref()
        .map(sanitize_description)
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| "(none)".to_string());
    let mut line = format!(
        "exit info: [{}] reason {} ({}), status {}, rss {} kB, pss {} kB, ts {}, pid {}",
        index,
        reason_name(record.reason),
        record.reason,
        record.status,
        record.rss_kb,
        record.pss_kb,
        record.timestamp_ms,
        record.pid
    );
    if let Some(proc) = &record.process_name {
        line.push_str(&format!(", proc {proc}"));
    }
    line.push_str(&format!(", desc: {desc}"));
    line
}

/// Format a whole query as log lines: the LMKD-report support
/// line first (it conditions every interpretation), then one
/// line per record, or the no-records line. Pure — unit-tested.
#[cfg(any(test, target_os = "android"))]
pub fn format_exit_query(query: &ExitQuery) -> Vec<String> {
    let mut lines = vec![format!(
        "exit info: low-memory-kill report supported: {}, {} previous exit record(s)",
        query.low_memory_kill_report_supported,
        query.records.len()
    )];
    if query.records.is_empty() {
        lines.push("exit info: no previous exit records".to_string());
    }
    for (i, record) in query.records.iter().enumerate() {
        let mut line = format_exit_record(record, i);
        if let Some(note) = interpret(record, query.low_memory_kill_report_supported) {
            line.push_str(&format!("; note: {note}"));
        }
        lines.push(line);
    }
    lines
}

/// Preserve a query to the durable file (overwrite — each launch
/// refreshes it with the latest history). Best-effort: a failed
/// write is ignored, never fatal. Takes the path so tests can
/// point it at a temp dir without touching the global logger.
#[cfg(any(test, target_os = "android"))]
pub fn preserve_exit_query(path: &Path, query: &ExitQuery) {
    let text = format_exit_query(query).join("\n") + "\n";
    let _ = std::fs::write(path, text);
}

/// Where the durable file lives: next to the startup log.
/// Android-only: the query is JNI.
#[cfg(target_os = "android")]
fn exit_info_path() -> Option<PathBuf> {
    crate::startup_log::log_dir().map(|d| d.join(EXIT_INFO_FILE_NAME))
}

/// Log a finished query (write-through lines) + preserve it to
/// the durable file. Runs on the Java UI thread (Android) — both
/// sinks are open/write/close per call, so they are safe from
/// any thread. Android-only: the query is JNI.
#[cfg(target_os = "android")]
fn report_exit_query(query: &ExitQuery) {
    for line in format_exit_query(query) {
        crate::startup_log::log(&line);
    }
    if let Some(path) = exit_info_path() {
        preserve_exit_query(&path, query);
    }
}

/// Capture the previous run's termination reason(s). Call once,
/// early in `main()`, after the startup log is initialised.
///
/// Android: posts the query to the Java UI thread (async — the
/// v0.2.0 `CalledFromWrongThreadException` lesson: no JNI on the
/// game thread). The result lands in the startup log + the
/// durable file when the looper runs it. Desktop: a logged no-op
/// (no JNI, no exit records).
pub fn collect_previous_exit_info() {
    #[cfg(target_os = "android")]
    {
        let Some(app) = bevy::android::ANDROID_APP.get() else {
            crate::startup_log::log("exit info skipped (ANDROID_APP not set)");
            return;
        };
        // Same shape as `android::apply_immersive_mode`: the
        // closure gets its own clone, `catch_unwind` keeps a bug
        // here from crashing the app (android-activity wraps the
        // looper callback in `abort_on_panic`).
        let app_for_ui_thread = app.clone();
        app.run_on_java_main_thread(Box::new(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                match query_exit_info(&app_for_ui_thread) {
                    Ok(query) => report_exit_query(&query),
                    Err(e) => {
                        crate::startup_log::log(&format!("exit info query failed: {e:?}"));
                    }
                }
            }));
        }));
    }
    #[cfg(not(target_os = "android"))]
    {
        crate::startup_log::log("exit info: Android-only (no exit records on desktop)");
    }
}

/// The JNI half of [`collect_previous_exit_info`]: runs on the
/// Java UI thread. `Activity.getSystemService("activity")` for
/// the `ActivityManager`, then
/// `getHistoricalProcessExitReasons(null, 0, MAX_RECORDS)` —
/// null package = this app's own records, pid 0 = all pids —
/// plus the static `ActivityManager.isLowMemoryKillReportSupported()`.
///
/// Hardening (same as `android::set_immersive_sticky`): a pending
/// Java exception is described (logcat) and cleared before this
/// returns, on the error path as well as the success path, so it
/// can never escape to the looper. Null VM/activity/manager/list
/// bail out with an error instead of calling into a null object.
#[cfg(target_os = "android")]
fn query_exit_info(
    app: &android_activity::AndroidApp,
) -> Result<ExitQuery, jni::errors::Error> {
    use jni::{objects::{JObject, JString, JValue}, JavaVM};
    let vm_ptr = app.vm_as_ptr();
    let activity_ptr = app.activity_as_ptr();
    if vm_ptr.is_null() || activity_ptr.is_null() {
        return Err(jni::errors::Error::NullPtr(
            "null VM or activity pointer",
        ));
    }
    let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }?;
    let mut env = vm.attach_current_thread()?;
    let outcome = (|| {
        let activity = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };
        // Context.ACTIVITY_SERVICE = "activity".
        let service_name: JObject = env.new_string("activity")?.into();
        let manager = env
            .call_method(
                &activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&service_name)],
            )?
            .l()?;
        if manager.is_null() {
            return Err(jni::errors::Error::NullPtr(
                "getSystemService(ACTIVITY_SERVICE) returned null",
            ));
        }
        // Static: does this device report lmkd kills as
        // REASON_LOW_MEMORY at all?
        let supported = env
            .call_static_method(
                "android/app/ActivityManager",
                "isLowMemoryKillReportSupported",
                "()Z",
                &[],
            )?
            .z()?;
        let list = env
            .call_method(
                &manager,
                "getHistoricalProcessExitReasons",
                "(Ljava/lang/String;II)Ljava/util/List;",
                &[
                    JValue::Object(&JObject::null()),
                    0i32.into(),
                    MAX_RECORDS.into(),
                ],
            )?
            .l()?;
        let mut records = Vec::new();
        if !list.is_null() {
            let size = env.call_method(&list, "size", "()I", &[])?.i()?;
            for i in 0..size.min(MAX_RECORDS) {
                let info = env
                    .call_method(&list, "get", "(I)Ljava/lang/Object;", &[i.into()])?
                    .l()?;
                if info.is_null() {
                    continue;
                }
                let reason = env.call_method(&info, "getReason", "()I", &[])?.i()?;
                let status = env.call_method(&info, "getStatus", "()I", &[])?.i()?;
                let desc_obj = env
                    .call_method(&info, "getDescription", "()Ljava/lang/String;", &[])?
                    .l()?;
                let description = if desc_obj.is_null() {
                    None
                } else {
                    let java_str = JString::from(desc_obj);
                    // Bind the String first: `Some(...?.into())`
                    // as the block's tail expression leaves a
                    // `?` temporary borrowing `java_str` past
                    // the block's end (E0597).
                    let text: String = env.get_string(&java_str)?.into();
                    Some(text)
                };
                let rss_kb = env.call_method(&info, "getRss", "()J", &[])?.j()?;
                let pss_kb = env.call_method(&info, "getPss", "()J", &[])?.j()?;
                let timestamp_ms =
                    env.call_method(&info, "getTimestamp", "()J", &[])?.j()?;
                let pid = env.call_method(&info, "getPid", "()I", &[])?.i()?;
                let proc_obj = env
                    .call_method(&info, "getProcessName", "()Ljava/lang/String;", &[])?
                    .l()?;
                let process_name = if proc_obj.is_null() {
                    None
                } else {
                    let java_str = JString::from(proc_obj);
                    // Same E0597 shape as `description` above:
                    // bind the String before the tail expression.
                    let text: String = env.get_string(&java_str)?.into();
                    Some(text)
                };
                records.push(ExitRecord {
                    reason,
                    status,
                    description,
                    rss_kb,
                    pss_kb,
                    timestamp_ms,
                    pid,
                    process_name,
                });
            }
        }
        Ok(ExitQuery {
            low_memory_kill_report_supported: supported,
            records,
        })
    })();
    // A pending Java exception must never escape to the looper:
    // describe it for logcat, then clear it.
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lmkd_record() -> ExitRecord {
        ExitRecord {
            reason: 3,
            status: 0,
            description: Some("low memory".to_string()),
            rss_kb: 587_076,
            pss_kb: 269_672,
            timestamp_ms: 1_793_123_456_789,
            pid: 5586,
            process_name: Some("com.dovahengine.inntest".to_string()),
        }
    }

    #[test]
    fn reason_names_match_the_sdk_constants() {
        // Values verified with `javap -constants` on the
        // android-34 stubs (0–16) and developer.android.com
        // (17–18, API 35+/36).
        let expected = [
            (0, "UNKNOWN"),
            (1, "EXIT_SELF"),
            (2, "SIGNALED"),
            (3, "LOW_MEMORY"),
            (4, "CRASH"),
            (5, "CRASH_NATIVE"),
            (6, "ANR"),
            (7, "INITIALIZATION_FAILURE"),
            (8, "PERMISSION_CHANGE"),
            (9, "EXCESSIVE_RESOURCE_USAGE"),
            (10, "USER_REQUESTED"),
            (11, "USER_STOPPED"),
            (12, "DEPENDENCY_DIED"),
            (13, "OTHER"),
            (14, "FREEZER"),
            (15, "PACKAGE_STATE_CHANGE"),
            (16, "PACKAGE_UPDATED"),
            (17, "MEMORY_LIMITER"),
            (18, "ANOMALY"),
        ];
        for (code, name) in expected {
            assert_eq!(reason_name(code), name, "code {code}");
        }
        // A future Android release's code degrades to UNKNOWN;
        // the formatted line still carries the number.
        assert_eq!(reason_name(99), "UNKNOWN");
        assert_eq!(reason_name(-1), "UNKNOWN");
    }

    #[test]
    fn interpret_distinguishes_supported_from_unsupported_sigkill() {
        // The lmkd kill itself: unambiguous.
        assert_eq!(
            interpret(&lmkd_record(), true),
            Some("system-reported low-memory kill")
        );
        // SIGKILL with LMKD reporting supported: NOT lmkd.
        let mut sigkill = lmkd_record();
        sigkill.reason = 2;
        sigkill.status = 9;
        let note = interpret(&sigkill, true).unwrap();
        assert!(note.contains("not the low-memory killer"), "{note}");
        // SIGKILL with LMKD reporting UNSUPPORTED: indistinguishable.
        let note = interpret(&sigkill, false).unwrap();
        assert!(note.contains("would look exactly like this"), "{note}");
        // Another signal: the status is the signal number.
        sigkill.status = 11;
        assert_eq!(
            interpret(&sigkill, true),
            Some("killed by signal (status = signal number)")
        );
        // Native crash, memory limiter, and the no-note case.
        let mut native = lmkd_record();
        native.reason = 5;
        assert_eq!(
            interpret(&native, true),
            Some("native crash (a tombstone may exist)")
        );
        let mut limiter = lmkd_record();
        limiter.reason = 17;
        assert_eq!(
            interpret(&limiter, true),
            Some("system memory-limiter kill")
        );
        let mut other = lmkd_record();
        other.reason = 13;
        assert_eq!(interpret(&other, true), None);
    }

    #[test]
    fn format_exit_record_renders_all_fields() {
        let line = format_exit_record(&lmkd_record(), 0);
        assert_eq!(
            line,
            "exit info: [0] reason LOW_MEMORY (3), status 0, rss 587076 kB, pss 269672 kB, ts 1793123456789, pid 5586, proc com.dovahengine.inntest, desc: low memory"
        );
    }

    #[test]
    fn format_exit_record_handles_missing_description_and_process() {
        let mut record = lmkd_record();
        record.description = None;
        record.process_name = None;
        let line = format_exit_record(&record, 1);
        assert!(line.contains("[1]"), "{line}");
        assert!(line.contains("desc: (none)"), "{line}");
        assert!(!line.contains("proc "), "{line}");
        // A blank description is (none), not empty.
        record.description = Some("   ".to_string());
        assert!(format_exit_record(&record, 0).contains("desc: (none)"));
    }

    #[test]
    fn sanitize_description_strips_newlines_and_caps_length() {
        assert_eq!(sanitize_description("a\nb\tc"), "a b c");
        let long = "x".repeat(500);
        assert_eq!(sanitize_description(&long).len(), 200);
        assert_eq!(sanitize_description("plain"), "plain");
    }

    #[test]
    fn format_exit_query_lists_records_most_recent_first() {
        let query = ExitQuery {
            low_memory_kill_report_supported: true,
            records: vec![lmkd_record(), {
                let mut r = lmkd_record();
                r.reason = 10;
                r.status = 0;
                r
            }],
        };
        let lines = format_exit_query(&query);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("supported: true"), "{}", lines[0]);
        assert!(lines[0].contains("2 previous exit record(s)"), "{}", lines[0]);
        assert!(lines[1].contains("[0] reason LOW_MEMORY (3)"), "{}", lines[1]);
        assert!(lines[1].contains("note: system-reported low-memory kill"), "{}", lines[1]);
        assert!(lines[2].contains("[1] reason USER_REQUESTED (10)"), "{}", lines[2]);
    }

    #[test]
    fn format_exit_query_reports_no_records() {
        let query = ExitQuery {
            low_memory_kill_report_supported: false,
            records: vec![],
        };
        let lines = format_exit_query(&query);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("supported: false"), "{}", lines[0]);
        assert_eq!(lines[1], "exit info: no previous exit records");
    }

    #[test]
    fn preserve_exit_query_writes_the_file() {
        let dir = std::env::temp_dir().join("dovah-exit-info-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(EXIT_INFO_FILE_NAME);
        let query = ExitQuery {
            low_memory_kill_report_supported: true,
            records: vec![lmkd_record()],
        };
        preserve_exit_query(&path, &query);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("supported: true"), "{text}");
        assert!(text.contains("reason LOW_MEMORY (3)"), "{text}");
        // Overwrite, not append: a second preserve replaces the file.
        let empty = ExitQuery {
            low_memory_kill_report_supported: true,
            records: vec![],
        };
        preserve_exit_query(&path, &empty);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("LOW_MEMORY"), "{text}");
        assert!(text.contains("no previous exit records"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
