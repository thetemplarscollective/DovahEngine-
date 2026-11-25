//! Startup-stage log (v0.2.2): a crash-safe diary of what the app
//! did, in a file Dylan can reach and send to Jarvis.
//!
//! v0.2.0 and v0.2.1 both crashed on Dylan's phone with no logcat
//! available to Jarvis, so the cause was guessed twice (wrongly the
//! second time). This module ends the guessing: every startup stage
//! appends one timestamped line to
//! `Downloads/dovahengine-startup.log` — the same folder as the
//! game files, which the app can already read — opening in append
//! mode and CLOSING the file after every line, so a crash loses at
//! most the line being written. The panic hook (installed before
//! any Bevy/Android init) appends the panic message, location and
//! a backtrace the same way.
//!
//! On launch the previous run's log is rotated to
//! `dovahengine-startup-prev.log`, so a crashed run's diary
//! survives the next launch, and the message screen shows its tail.
//!
//! The log directory is the first writable one of: Downloads,
//! the app's external files folder, the app's internal files
//! folder (Android); the system temp dir on desktop. If none is
//! writable the logger silently no-ops — logging must never crash
//! the app it is diagnosing.
//!
//! All functions are thread-safe (the ESM parse runs on a worker
//! thread and logs from there) and never panic.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The log file name (current run).
pub const LOG_FILE_NAME: &str = "dovahengine-startup.log";
/// The rotated previous run's log.
pub const PREV_LOG_FILE_NAME: &str = "dovahengine-startup-prev.log";
/// Flag file: when present in Downloads, immersive fullscreen is
/// skipped (diagnostic kill-switch for the JNI path).
/// Android-only in practice: the only caller is the Android
/// immersive path, so desktop builds would warn it is unused.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const NO_IMMERSIVE_FLAG_NAME: &str = "dovahengine-no-immersive";

/// Package name, for the app-specific fallback directories.
/// Android-only: the desktop candidate list is just the temp dir.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const PACKAGE_NAME: &str = "com.dovahengine.inntest";

/// Logger state: the chosen log path (None until [`init`], or when
/// no directory was writable) and the start instant for timestamps.
struct State {
    path: Option<PathBuf>,
    prev_path: Option<PathBuf>,
    start: Instant,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| {
        Mutex::new(State {
            path: None,
            prev_path: None,
            start: Instant::now(),
        })
    })
}

/// Candidate log directories, best first. Downloads is first
/// because Dylan can reach it; the app-specific folders need no
/// file permission, so the log still lands when permission is
/// denied (the message-screen path).
fn candidate_dirs() -> Vec<PathBuf> {
    #[cfg(target_os = "android")]
    {
        vec![
            PathBuf::from("/storage/emulated/0/Download"),
            PathBuf::from("/sdcard/Download"),
            PathBuf::from("/storage/emulated/0/Android/data")
                .join(PACKAGE_NAME)
                .join("files"),
            PathBuf::from("/data/data").join(PACKAGE_NAME).join("files"),
        ]
    }
    #[cfg(not(target_os = "android"))]
    {
        vec![std::env::temp_dir()]
    }
}

/// Initialize the logger: pick the first writable directory,
/// rotate any previous log to `*-prev.log`, and write the header
/// line. Call FIRST in `main()`, before any Bevy/Android init.
/// Returns the chosen log path (None when no directory worked).
pub fn init() -> Option<PathBuf> {
    let mut chosen: Option<(PathBuf, bool)> = None;
    for dir in candidate_dirs() {
        let _ = fs::create_dir_all(&dir);
        let path = dir.join(LOG_FILE_NAME);
        // Did a previous run leave a log here? Check BEFORE the
        // probe below creates the file — otherwise every fresh
        // start "rotates" the empty file it just created.
        let existed = path.is_file();
        // Probe writability by opening in append mode.
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(_) => {
                chosen = Some((path, existed));
                break;
            }
            Err(_) => continue,
        }
    }
    let Some((path, existed)) = chosen else {
        eprintln!("startup log: no writable log directory, logging disabled");
        return None;
    };
    // Rotate the previous run's log so a crashed run's diary
    // survives this launch. Best effort: a stale prev file is
    // replaced, a failed rename is ignored (the new log still
    // starts fresh below). Only when a previous log existed.
    let prev_path = path.with_file_name(PREV_LOG_FILE_NAME);
    let rotated = if existed {
        let _ = fs::remove_file(&prev_path);
        fs::rename(&path, &prev_path).is_ok()
    } else {
        false
    };
    if let Ok(mut guard) = state().lock() {
        guard.path = Some(path.clone());
        guard.prev_path = Some(prev_path.clone());
        guard.start = Instant::now();
    }
    write_line(&format!(
        "dovahengine startup log (v{}) — previous run {}",
        env!("CARGO_PKG_VERSION"),
        if rotated {
            "rotated to prev log"
        } else {
            "none"
        }
    ));
    Some(path)
}

/// Append one timestamped line to the log (open, append, close —
/// crash-safe) and mirror it to stderr (logcat). Never panics;
/// silently drops the line when the logger is not initialized or
/// the write fails.
pub fn log(message: &str) {
    let elapsed = state()
        .lock()
        .map(|g| g.start.elapsed())
        .unwrap_or_default();
    write_line(&format!("[+{:.3}s] {message}", elapsed.as_secs_f32()));
}

/// Engine clock (time since [`init`], or since process start
/// before `init`). The diagnostic module (`diag`) stamps each
/// buffered event with this clock at record time, so a stall
/// still shows as a gap between consecutive `diag:` lines even
/// though the lines are written later by a flush. Zero before
/// the logger is initialized or when the state lock fails.
pub fn elapsed() -> Duration {
    state()
        .lock()
        .map(|g| g.start.elapsed())
        .unwrap_or_default()
}

/// Write pre-formatted lines (already timestamped by the caller)
/// to the log with ONE file open. The diagnostic module
/// (`diag::flush`) uses this: a 5 s flush can hold ~2,100 lines,
/// and one open per line (as in [`log`]) would be ~2,100
/// open/append/close syscalls in a burst — a periodic hitch on
/// the phone. One open per flush keeps the flush cheap. File
/// only, no stderr mirror: ~400 lines/s would flood logcat's ring
/// buffer and evict other diagnostics (the single `device_lost`
/// line IS mirrored, by `diag::device_lost`, for that reason).
/// Never panics; silently drops the batch when the logger is not
/// initialized or the write fails.
pub fn log_batch(lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let path = match state().lock() {
        Ok(guard) => guard.path.clone(),
        Err(_) => return,
    };
    let Some(path) = path else {
        return;
    };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        for line in lines {
            let _ = writeln!(file, "{line}");
        }
        // The handle drops here: the batch is on disk before
        // this returns (append + close per flush).
    }
}

/// Like [`log`], with the process's current resident memory
/// appended (`RSS ~123 MB` on Linux via `/proc/self/statm`).
/// Cheap enough to call at every stage boundary.
pub fn log_rss(message: &str) {
    match rss_mb() {
        Some(mb) => log(&format!("{message} (RSS ~{mb} MB)")),
        None => log(message),
    }
}

/// Resident set size in MB, from `/proc/self/statm` (Linux and
/// Android). `None` anywhere else, or when the file cannot be read.
pub fn rss_mb() -> Option<u64> {
    let text = fs::read_to_string("/proc/self/statm").ok()?;
    let resident_pages: u64 = text.split_whitespace().nth(1)?.parse().ok()?;
    // Page size is 4 KiB on every Android device and on x86_64
    // Linux; the value is an estimate for the log, not accounting.
    Some(resident_pages * 4 / 1024)
}

// ---------------------------------------------------------------------------
// Continuous memory telemetry (crash investigation, v0.4.19+).
// The Trader crashes left no panic and no error, so memory is the
// missing axis: RSS growth, system-wide pressure, and page faults
// distinguish a memory-pressure death from a driver/thermal one.
// Every reader is best-effort (`None` when its /proc file is
// absent) and every parser is pure + unit-tested on fixtures, so
// the log omits what it cannot read instead of faking a 0.

/// System memory from `/proc/meminfo`: (total MB, available MB).
/// `MemAvailable` is the kernel's estimate of memory available
/// for new allocations without swapping — the system-wide
/// pressure signal. `None` off Linux/Android.
pub fn meminfo_mb() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    parse_meminfo(&text)
}

fn parse_meminfo(text: &str) -> Option<(u64, u64)> {
    let mut total = None;
    let mut avail = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("MemTotal:") => total = parts.next()?.parse::<u64>().ok(),
            Some("MemAvailable:") => avail = parts.next()?.parse::<u64>().ok(),
            _ => {}
        }
    }
    Some((total? / 1024, avail? / 1024))
}

/// System swap from `/proc/meminfo`: (total MB, free MB).
/// On Android the swap device is zram (compressed RAM); lmkd's
/// 2026-11-20 kill of the game cited "swap is low" alongside
/// the breached min watermark, so this is the system-side
/// signal to pair with the process's own VmSwap. `None` off
/// Linux/Android. Both keys are always present in meminfo on
/// Linux (0 when no swap is configured).
pub fn swapinfo_mb() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    parse_swapinfo(&text)
}

fn parse_swapinfo(text: &str) -> Option<(u64, u64)> {
    let mut total = None;
    let mut free = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("SwapTotal:") => total = parts.next()?.parse::<u64>().ok(),
            Some("SwapFree:") => free = parts.next()?.parse::<u64>().ok(),
            _ => {}
        }
    }
    Some((total? / 1024, free? / 1024))
}

/// Peak resident set size (VmHWM) in MB, from
/// `/proc/self/status`. The high-water mark survives transient
/// frees, so a crash preceded by a spike still shows it.
pub fn peak_rss_mb() -> Option<u64> {
    let text = fs::read_to_string("/proc/self/status").ok()?;
    parse_status_kb(&text, "VmHWM:").map(|kb| kb / 1024)
}

/// Swapped-out memory (VmSwap) in MB, from `/proc/self/status`.
/// On Android the swap device is zram (compressed RAM) — a
/// non-zero value means the kernel has already pushed this
/// process's pages out under pressure.
pub fn swap_mb() -> Option<u64> {
    let text = fs::read_to_string("/proc/self/status").ok()?;
    parse_status_kb(&text, "VmSwap:").map(|kb| kb / 1024)
}

/// One `Key: <kB>` field from `/proc/self/status` text.
fn parse_status_kb(text: &str, key: &str) -> Option<u64> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() == Some(key) {
            return parts.next()?.parse::<u64>().ok();
        }
    }
    None
}

/// Memory pressure (PSI) from `/proc/pressure/memory`: (some
/// avg10, full avg10) — the percentage of the last 10 s in which
/// at least one task (some) or ALL non-idle tasks (full) stalled
/// on memory. Present on Android 10+ (kernel 4.20+); `None` on
/// older kernels.
pub fn memory_pressure() -> Option<(f32, f32)> {
    let text = fs::read_to_string("/proc/pressure/memory").ok()?;
    parse_pressure(&text)
}

fn parse_pressure(text: &str) -> Option<(f32, f32)> {
    let mut some = None;
    let mut full = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let which = parts.next()?;
        // Fields look like "avg10=0.18"; find the avg10 one.
        let avg10 = parts.find_map(|f| f.strip_prefix("avg10=")?.parse::<f32>().ok());
        match which {
            "some" => some = avg10,
            "full" => full = avg10,
            _ => {}
        }
    }
    Some((some?, full?))
}

/// Page faults from `/proc/self/stat`: (minor, major). Major
/// faults mean the page had to be read back from disk/swap — a
/// rising major-fault count under memory pressure is the kernel
/// paging the process back in.
pub fn page_faults() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/self/stat").ok()?;
    parse_stat_faults(&text)
}

fn parse_stat_faults(text: &str) -> Option<(u64, u64)> {
    // The comm field is parenthesised and may itself contain
    // spaces or parens — split after the LAST ')'.
    let after = text.rsplit_once(')')?.1;
    let fields: Vec<&str> = after.split_whitespace().collect();
    // After comm: state(3) ppid(4) pgrp(5) session(6) tty_nr(7)
    // tpgid(8) flags(9) minflt(10) cminflt(11) majflt(12) — so
    // minflt is index 7 and majflt index 9 of the post-paren list.
    let minflt = fields.get(7)?.parse::<u64>().ok()?;
    let majflt = fields.get(9)?.parse::<u64>().ok()?;
    Some((minflt, majflt))
}

/// Frame counter for the first-frame marker. Call once per Update
/// tick: logs on tick 1 ("first update tick") and tick 2 ("second
/// update tick — first frame rendered", since Update 2 only runs
/// after frame 1 has rendered). Silent after that. Shared by the
/// main app and the message app; the count resets per process.
static FRAME_TICK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Log the first-frame marker (see [`FRAME_TICK`]).
pub fn log_frame_tick() {
    let tick = FRAME_TICK.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    match tick {
        1 => log_rss("first update tick"),
        2 => log("second update tick — first frame rendered"),
        _ => {}
    }
}

/// Whether the immersive-mode kill-switch flag file exists in
/// Downloads. Checked by `android::apply_immersive_mode`.
/// Android-only in practice: the only caller is Android-gated.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn no_immersive_flag() -> bool {
    #[cfg(target_os = "android")]
    {
        PathBuf::from("/storage/emulated/0/Download")
            .join(NO_IMMERSIVE_FLAG_NAME)
            .is_file()
            || PathBuf::from("/sdcard/Download")
                .join(NO_IMMERSIVE_FLAG_NAME)
                .is_file()
    }
    #[cfg(not(target_os = "android"))]
    {
        std::env::temp_dir().join(NO_IMMERSIVE_FLAG_NAME).is_file()
    }
}

/// The directory the startup log lives in (its parent folder),
/// for sidecar files like the exit-info record (Order 2).
/// `None` before `init()` runs or when no directory worked.
/// Android-or-test only: the only caller is the Android
/// exit-info path (plus its unit test) — a desktop non-test
/// build would warn it as dead code.
#[cfg(any(test, target_os = "android"))]
pub fn log_dir() -> Option<PathBuf> {
    let path = state().lock().ok().and_then(|g| g.path.clone())?;
    path.parent().map(|p| p.to_path_buf())
}

/// Swap I/O counters from `/proc/vmstat`: (pswpin, pswpout) —
/// pages swapped in / out since boot. SYSTEM-wide (all
/// processes), not per-process: they show swap ACTIVITY, not
/// this process's swap faults. Paired with the process's own
/// major faults (page_faults) and VmSwap (swap_mb), a rising
/// pswpin alongside rising major faults is the thrash
/// signature; /proc/self/status does NOT separate file-backed
/// faults from swap faults, so this is the closest the kernel
/// offers. `None` off Linux/Android.
pub fn vmstat_swap() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/vmstat").ok()?;
    parse_vmstat_swap(&text)
}

fn parse_vmstat_swap(text: &str) -> Option<(u64, u64)> {
    let mut pswpin = None;
    let mut pswpout = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("pswpin") => pswpin = parts.next()?.parse::<u64>().ok(),
            Some("pswpout") => pswpout = parts.next()?.parse::<u64>().ok(),
            _ => {}
        }
    }
    Some((pswpin?, pswpout?))
}

/// Hottest thermal zone in °C, from
/// `/sys/class/thermal/thermal_zone*/temp` (millidegrees C).
/// The max across zones is the thermal signal: a phone
/// throttling under sustained load shows up here before it
/// shows up in frame times. Zones reporting above 150 °C are
/// discarded as broken sensors (silicon is dead long before
/// that). `None` when no zone reads (desktops/VMs without
/// thermal zones, or Android builds without sysfs access).
pub fn thermal_max_c() -> Option<f32> {
    let mut max: Option<f32> = None;
    let dir = fs::read_dir("/sys/class/thermal").ok()?;
    for entry in dir.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("thermal_zone") {
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path().join("temp")) else {
            continue;
        };
        if let Some(c) = parse_thermal_milli(&text) {
            if c <= 150.0 {
                max = Some(max.map_or(c, |m: f32| m.max(c)));
            }
        }
    }
    max
}

fn parse_thermal_milli(text: &str) -> Option<f32> {
    text.trim().parse::<i64>().ok().map(|m| m as f32 / 1000.0)
}

/// cpu0's current frequency in MHz, from
/// `/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq`
/// (kHz). cpu0 is a little core on the S25, so this is an
/// indicative frequency, not the big-core max — a sustained
/// drop under load still reads as throttling. `None` when
/// cpufreq is not exposed.
pub fn cpu_freq_mhz() -> Option<u64> {
    let text =
        fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq").ok()?;
    parse_cpu_freq_khz(&text)
}

fn parse_cpu_freq_khz(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok().map(|khz| khz / 1000)
}

/// The last `n` lines of the previous run's log, for the message
/// screen's crash viewer. `None` when there is no previous log.
pub fn prev_log_tail(n: usize) -> Option<String> {
    let prev = state().lock().ok().and_then(|g| g.prev_path.clone())?;
    let text = fs::read_to_string(prev).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    Some(lines[start..].join("\n"))
}

/// Install the panic hook: append the panic message, location and
/// a backtrace to the log, then run the default hook (so logcat
/// still gets the panic). Install FIRST in `main()`, before any
/// Bevy/Android init — a panic during startup is exactly what this
/// is for. The hook itself never panics: logging is best-effort.
pub fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic payload".to_string()
        };
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown location".to_string());
        log(&format!("PANIC: {message} at {location}"));
        // A backtrace is gold when the panic is inside a library;
        // force-capture (no RUST_BACKTRACE on the phone) and cap
        // the length so one panic cannot fill the log.
        let backtrace = std::backtrace::Backtrace::force_capture();
        let text = backtrace.to_string();
        let capped: String = text.chars().take(4096).collect();
        for line in capped.lines().take(40) {
            log(&format!("  bt: {line}"));
        }
        default_hook(info);
    }));
}

/// Write one line (no timestamp — the caller formats it). Opens
/// in append mode and drops the handle: nothing is buffered, so a
/// crash after this returns cannot lose the line. Also mirrors to
/// stderr. Never panics.
fn write_line(line: &str) {
    eprintln!("{line}");
    let path = match state().lock() {
        Ok(guard) => guard.path.clone(),
        Err(_) => return,
    };
    let Some(path) = path else {
        return;
    };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
        // The handle drops here: the line is on disk before this
        // returns (append + close per line — the whole point).
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// Serialises the tests that touch the global logger. Unique
    /// temp dirs are not enough: the logger's *pointer* is global,
    /// so one test's `point_logger_at` can steal another test's
    /// `log` calls mid-test (flaky failure seen 2026-11-14:
    /// `log_lines_land_in_the_file` failed when its lines landed
    /// in a sibling test's directory). Each logger test holds this
    /// for its whole body.
    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn hold_logger_lock() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A fresh temp directory per test (the logger's global state
    /// is shared, so tests that write must not share a path).
    fn test_dir() -> PathBuf {
        let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("dovah-startup-log-test-{n}"));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    /// Point the global logger at `dir` directly (bypasses
    /// [`init`]'s candidate list, which is platform-fixed).
    fn point_logger_at(dir: &std::path::Path) {
        if let Ok(mut guard) = state().lock() {
            guard.path = Some(dir.join(LOG_FILE_NAME));
            guard.prev_path = Some(dir.join(PREV_LOG_FILE_NAME));
            guard.start = Instant::now();
        }
    }

    #[test]
    fn log_lines_land_in_the_file() {
        let _guard = hold_logger_lock();
        let dir = test_dir();
        point_logger_at(&dir);
        log("stage one");
        log("stage two");
        let text = fs::read_to_string(dir.join(LOG_FILE_NAME)).unwrap();
        assert!(text.contains("stage one"), "log was:\n{text}");
        assert!(text.contains("stage two"), "log was:\n{text}");
        // Timestamp prefix on every line.
        for line in text.lines() {
            assert!(line.starts_with("[+"), "line had no timestamp: {line}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_keeps_the_previous_run() {
        let _guard = hold_logger_lock();
        let dir = test_dir();
        // A "previous run" log already on disk.
        fs::write(dir.join(LOG_FILE_NAME), "old run line\n").unwrap();
        // init() would rotate it — simulate the rotation the same
        // way init does (rename current to prev, start fresh).
        let prev = dir.join(PREV_LOG_FILE_NAME);
        let _ = fs::remove_file(&prev);
        fs::rename(dir.join(LOG_FILE_NAME), &prev).unwrap();
        point_logger_at(&dir);
        log("new run line");
        let prev_text = fs::read_to_string(&prev).unwrap();
        assert!(prev_text.contains("old run line"));
        let cur_text = fs::read_to_string(dir.join(LOG_FILE_NAME)).unwrap();
        assert!(cur_text.contains("new run line"));
        assert!(!cur_text.contains("old run line"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prev_log_tail_returns_the_last_lines() {
        let _guard = hold_logger_lock();
        let dir = test_dir();
        let mut prev = String::new();
        for i in 0..10 {
            prev.push_str(&format!("line {i}\n"));
        }
        fs::write(dir.join(PREV_LOG_FILE_NAME), prev).unwrap();
        point_logger_at(&dir);
        let tail = prev_log_tail(3).unwrap();
        assert!(tail.contains("line 7"));
        assert!(tail.contains("line 9"));
        assert!(!tail.contains("line 0\n"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_dir_is_the_log_files_parent() {
        let _guard = hold_logger_lock();
        let dir = test_dir();
        point_logger_at(&dir);
        assert_eq!(log_dir(), Some(dir.clone()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn vmstat_swap_parses_pswpin_pswpout() {
        let text = "nr_free_pages 12345\npswpin 678\npswpout 9012\npgfault 345678\n";
        assert_eq!(parse_vmstat_swap(text), Some((678, 9012)));
        // Missing either counter: None, not a faked 0.
        assert_eq!(parse_vmstat_swap("pswpin 1\n"), None);
        assert_eq!(parse_vmstat_swap(""), None);
    }

    #[test]
    fn vmstat_swap_reads_on_linux() {
        // /proc/vmstat exists on any Linux (and Android).
        let (pin, pout) = vmstat_swap().expect("vmstat readable on Linux");
        let _ = (pin, pout);
    }

    #[test]
    fn thermal_parses_millidegrees() {
        assert_eq!(parse_thermal_milli("61250\n"), Some(61.25));
        assert_eq!(parse_thermal_milli("45000"), Some(45.0));
        assert_eq!(parse_thermal_milli("not a number"), None);
        assert_eq!(parse_thermal_milli(""), None);
    }

    #[test]
    fn cpu_freq_parses_khz_to_mhz() {
        assert_eq!(parse_cpu_freq_khz("2841600\n"), Some(2841));
        assert_eq!(parse_cpu_freq_khz("300000"), Some(300));
        assert_eq!(parse_cpu_freq_khz("x"), None);
    }

    #[test]
    fn rss_reads_on_linux() {
        // /proc/self/statm exists on this machine and on Android.
        let mb = rss_mb();
        assert!(mb.is_some(), "statm unreadable on this platform");
        assert!(mb.unwrap() > 0);
    }

    #[test]
    fn parse_meminfo_reads_total_and_available() {
        let text = "MemTotal:       12288000 kB\nMemFree:          123456 kB\nMemAvailable:    4200000 kB\n";
        assert_eq!(parse_meminfo(text), Some((12000, 4101)));
        // A missing field is None, not a faked 0.
        assert_eq!(parse_meminfo("MemTotal: 12288000 kB\n"), None);
        assert_eq!(parse_meminfo(""), None);
    }

    #[test]
    fn parse_swapinfo_reads_total_and_free() {
        let text = "MemTotal:       12288000 kB\nSwapTotal:       8192000 kB\nSwapFree:        1228800 kB\n";
        assert_eq!(parse_swapinfo(text), Some((8000, 1200)));
        // No swap configured: both keys present, both 0.
        assert_eq!(
            parse_swapinfo("SwapTotal: 0 kB\nSwapFree: 0 kB\n"),
            Some((0, 0))
        );
        // A missing field is None, not a faked 0.
        assert_eq!(parse_swapinfo("SwapTotal: 8192000 kB\n"), None);
        assert_eq!(parse_swapinfo(""), None);
    }

    #[test]
    fn parse_status_kb_reads_vmhwm_and_vmswap() {
        let text = "Name:\tdovah-app\nVmRSS:\t  642000 kB\nVmHWM:\t 1519000 kB\nVmSwap:\t       0 kB\n";
        assert_eq!(parse_status_kb(text, "VmHWM:"), Some(1519000));
        assert_eq!(parse_status_kb(text, "VmSwap:"), Some(0));
        assert_eq!(parse_status_kb(text, "VmRSS:"), Some(642000));
        assert_eq!(parse_status_kb(text, "NoSuchKey:"), None);
    }

    #[test]
    fn parse_pressure_reads_some_and_full_avg10() {
        let text = "some avg10=0.18 avg60=0.08 avg300=0.11 total=13027498\nfull avg10=0.00 avg60=0.07 avg300=0.09 total=11714465\n";
        let (some, full) = parse_pressure(text).expect("both lines parse");
        assert!((some - 0.18).abs() < 1e-6);
        assert!((full - 0.00).abs() < 1e-6);
        assert_eq!(parse_pressure("some avg10=0.18 avg60=0.08 total=1\n"), None);
        assert_eq!(parse_pressure(""), None);
    }

    #[test]
    fn parse_stat_faults_reads_min_and_maj() {
        // Fields after comm: state ppid pgrp session tty_nr
        // tpgid flags minflt cminflt majflt ... — the comm
        // itself contains spaces and parens, so the split must
        // use the LAST ')'.
        let text = "12345 (my app (test)) R 1 1 1 0 -1 4194304 109 0 2 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0";
        assert_eq!(parse_stat_faults(text), Some((109, 2)));
        assert_eq!(parse_stat_faults("no parens here"), None);
        assert_eq!(parse_stat_faults("(x) R 1"), None);
    }

    #[test]
    fn meminfo_and_status_and_faults_read_on_linux() {
        let (total, avail) = meminfo_mb().expect("meminfo readable on Linux");
        assert!(total > 0 && avail > 0 && avail <= total);
        let peak = peak_rss_mb().expect("status readable on Linux");
        assert!(peak > 0);
        // Swap reads (usually 0 on this box — the read must
        // succeed, the value is whatever the kernel says).
        assert!(swap_mb().is_some());
        let (swap_total, swap_free) = swapinfo_mb().expect("swapinfo readable on Linux");
        assert!(swap_free <= swap_total);
        let (min, maj) = page_faults().expect("stat readable on Linux");
        assert!(min > 0);
        let _ = maj;
    }

    #[test]
    fn pressure_reads_when_the_kernel_exposes_it() {
        // PSI exists on this box (kernel 4.20+) and on Android
        // 10+; the test asserts the parse, not the presence —
        // a kernel without PSI returns None, which the memory
        // line omits rather than faking.
        if let Some((some, full)) = memory_pressure() {
            assert!(some >= 0.0 && some <= 100.0);
            assert!(full >= 0.0 && full <= 100.0);
        }
    }
}
