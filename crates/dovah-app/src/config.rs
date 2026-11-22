//! `dovahengine.cfg` — runtime configuration in the data dir.
//!
//! Shared by the texture-cache budget (Cortana, Fix 1b — the
//! loading-regression fix) and the anisotropy default (Ultron,
//! E2 — the Linear + 4x measurement build). One file, one
//! parser, two consumers: each consumer reads its own key from
//! the parsed [`DovahConfig`].
//!
//! Format: `key=value` lines in `dovahengine.cfg` in the data
//! dir (the phone's Downloads on Android, `test-data/` on
//! desktop — the same dir the ESM search finds). `#` starts a
//! comment line; blank lines are ignored; surrounding
//! whitespace is trimmed. Unknown keys and malformed lines are
//! ignored (and noted). A missing file is NOT an error — it
//! means "defaults".
//!
//! Keys:
//! - `texture_cache_budget_mb` — the texture cache's byte
//!   budget in MiB. Default 4096 (the measurement build);
//!   1024 selects the v0.4.18 baseline for the A/B
//!   comparison. Clamped to [256, 8192].
//! - `anisotropy` — the sampler anisotropy level. Default 4
//!   (the E2 measurement build); 1 selects the Linear + 1x
//!   baseline. Clamped to [1, 16] (matches the
//!   `ANISOTROPY_OVERRIDE` clamp in convert.rs).
//! - `render_diag` — the Order 7 render diagnostic:
//!   flame-opaque / flame-white / flame-raw-tex / flame-add /
//!   face-unlit. Default: none. The value is stored raw and
//!   parsed by the caller (`effective_render_diag` in lib.rs);
//!   an unknown value is ignored with a note. The CLI flag
//!   `--render-diag` wins over this key.
//! - `persistent_cache` — the persistent disk cache toggle:
//!   `on` / `off`. Default `off` (the cache is off by default
//!   behind this toggle throughout; rev2 §3.1). Until the
//!   budget key below is also set, the toggle does nothing.
//! - `persistent_cache_budget_mb` — the disk cache's byte
//!   budget in MiB. Default 0 = disabled (no default disk
//!   budget number is set anywhere — rev2 §3.1; the owner
//!   sets it from the free-space measurement). Clamped to
//!   [0, 16384] (the ceiling is a typo guard: 16 GiB is the
//!   largest sane budget on a 512 GB phone).
//! - `no_shadows` — the frame-rate phase's shadow A/B:
//!   `on` / `off`. Default `off` (shadows on). When on, no
//!   point light casts shadows (0 shadow views everywhere) —
//!   the phone measurement that sizes the D8
//!   static-shadow-maps lever. The CLI flag `--no-shadows`
//!   wins over this key (see `effective_no_shadows` in
//!   lib.rs). Inert when unset.
//!
//! This module is std-only on purpose: it has no Bevy or
//! crate dependencies, so the parser is unit-testable in
//! isolation (and so Ultron's E2 wiring can reuse it without
//! pulling in the cache). The caller logs the returned notes
//! (this module never writes to the startup log itself).

use std::path::Path;

/// Measurement default: 4 GiB — the inn+exterior working set
/// (3,879 MB) fits, so boundary eviction has nothing to do for
/// Riverwood. NOT approved as permanent (Dylan 03:27 EST) —
/// the phone log decides between this and the baseline.
pub const DEFAULT_TEXTURE_CACHE_BUDGET_MB: u64 = 4096;

/// The v0.4.18 baseline: 1 GiB — the D4 bound that caused the
/// re-decode regression. Selectable for the A/B comparison.
pub const BASELINE_TEXTURE_CACHE_BUDGET_MB: u64 = 1024;

/// Sane bounds for the budget: 256 MiB still holds a useful
/// cache (a single 4096^2 texture is 85 MB); 8 GiB is the
/// ceiling on a 12 GB phone (a typo must not OOM the device).
pub const MIN_TEXTURE_CACHE_BUDGET_MB: u64 = 256;
pub const MAX_TEXTURE_CACHE_BUDGET_MB: u64 = 8192;

/// Measurement default: Linear + 4x (E2, Dylan-approved as a
/// measurement build). 1 selects the Linear + 1x baseline.
pub const DEFAULT_ANISOTROPY: u32 = 4;
pub const MIN_ANISOTROPY: u32 = 1;
pub const MAX_ANISOTROPY: u32 = 16;

/// Typo guard for the disk-cache budget: 16 GiB is the largest
/// sane budget on a 512 GB phone. There is NO default disk
/// budget — the config default is 0 (disabled), and the owner
/// sets the budget from the free-space measurement (rev2 §3.1).
pub const MAX_PERSISTENT_CACHE_BUDGET_MB: u64 = 16384;

/// The parsed configuration. Missing keys take the defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DovahConfig {
    /// Texture cache budget in MiB (default 4096).
    pub texture_cache_budget_mb: u64,
    /// Sampler anisotropy level (default 4).
    pub anisotropy: u32,
    /// Order 7 render diagnostic, raw as read (default none).
    /// Parsed by the caller — this module stays std-only.
    pub render_diag: Option<String>,
    /// Persistent disk cache toggle (default off).
    pub persistent_cache: bool,
    /// Disk cache budget in MiB (default 0 = disabled).
    pub persistent_cache_budget_mb: u64,
    /// Shadow A/B toggle (default off = shadows on).
    pub no_shadows: bool,
}

impl Default for DovahConfig {
    fn default() -> Self {
        DovahConfig {
            texture_cache_budget_mb: DEFAULT_TEXTURE_CACHE_BUDGET_MB,
            anisotropy: DEFAULT_ANISOTROPY,
            render_diag: None,
            persistent_cache: false,
            persistent_cache_budget_mb: 0,
            no_shadows: false,
        }
    }
}

impl DovahConfig {
    /// The cache budget in bytes.
    pub fn texture_cache_budget_bytes(&self) -> u64 {
        self.texture_cache_budget_mb * 1024 * 1024
    }

    /// The disk cache budget in bytes (0 = disabled).
    pub fn persistent_cache_budget_bytes(&self) -> u64 {
        self.persistent_cache_budget_mb * 1024 * 1024
    }
}

/// Parse the file contents (pure — unit-testable without I/O).
/// Returns the config plus note lines for the caller to log
/// (ignored lines, clamps, unknown keys). A note is emitted
/// only when something actually needed noting; a clean file
/// yields no notes.
pub fn parse_contents(contents: &str) -> (DovahConfig, Vec<String>) {
    let mut config = DovahConfig::default();
    let mut notes = Vec::new();
    for (i, raw_line) in contents.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            notes.push(format!("config: line {} ignored (no '='): {line}", i + 1));
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "texture_cache_budget_mb" => match value.parse::<u64>() {
                Ok(mb) => {
                    let clamped = mb.clamp(
                        MIN_TEXTURE_CACHE_BUDGET_MB,
                        MAX_TEXTURE_CACHE_BUDGET_MB,
                    );
                    if clamped != mb {
                        notes.push(format!(
                            "config: texture_cache_budget_mb {mb} clamped to {clamped}"
                        ));
                    }
                    config.texture_cache_budget_mb = clamped;
                }
                Err(_) => notes.push(format!(
                    "config: texture_cache_budget_mb '{value}' is not a number, keeping default {}",
                    config.texture_cache_budget_mb
                )),
            },
            "anisotropy" => match value.parse::<u32>() {
                Ok(level) => {
                    let clamped = level.clamp(MIN_ANISOTROPY, MAX_ANISOTROPY);
                    if clamped != level {
                        notes.push(format!(
                            "config: anisotropy {level} clamped to {clamped}"
                        ));
                    }
                    config.anisotropy = clamped;
                }
                Err(_) => notes.push(format!(
                    "config: anisotropy '{value}' is not a number, keeping default {}",
                    config.anisotropy
                )),
            },
            // Stored raw; parsed by effective_render_diag in
            // lib.rs (an unknown value is ignored with a note
            // there, never a hard error here).
            "render_diag" => {
                config.render_diag = Some(value.to_string());
            }
            // The disk-cache toggle: on/off only. Anything else
            // is noted and the default (off) is kept — a typo
            // must not silently enable the cache.
            "persistent_cache" => match value {
                "on" => config.persistent_cache = true,
                "off" => config.persistent_cache = false,
                _ => notes.push(format!(
                    "config: persistent_cache '{value}' is not on/off, keeping off"
                )),
            },
            "persistent_cache_budget_mb" => match value.parse::<u64>() {
                Ok(mb) => {
                    let clamped = mb.clamp(0, MAX_PERSISTENT_CACHE_BUDGET_MB);
                    if clamped != mb {
                        notes.push(format!(
                            "config: persistent_cache_budget_mb {mb} clamped to {clamped}"
                        ));
                    }
                    config.persistent_cache_budget_mb = clamped;
                }
                Err(_) => notes.push(format!(
                    "config: persistent_cache_budget_mb '{value}' is not a number, keeping default {}",
                    config.persistent_cache_budget_mb
                )),
            },
            // The shadow A/B toggle: on/off only. Anything
            // else is noted and the default (off = shadows on)
            // is kept — a typo must not silently kill shadows.
            "no_shadows" => match value {
                "on" => config.no_shadows = true,
                "off" => config.no_shadows = false,
                _ => notes.push(format!(
                    "config: no_shadows '{value}' is not on/off, keeping off"
                )),
            },
            _ => notes.push(format!("config: unknown key '{key}' ignored")),
        }
    }
    (config, notes)
}

/// Load `dovahengine.cfg` from the data dir. A missing file
/// yields the defaults with one note (that is the normal case
/// — most runs have no config file); an unreadable file yields
/// the defaults with one note. The caller logs the notes via
/// `startup_log` (this module never logs on its own).
pub fn load(data_dir: &Path) -> (DovahConfig, Vec<String>) {
    let path = data_dir.join("dovahengine.cfg");
    match std::fs::read_to_string(&path) {
        Ok(contents) => {
            let (config, mut notes) = parse_contents(&contents);
            let diag = config
                .render_diag
                .as_deref()
                .map(|d| format!(", render_diag={d}"))
                .unwrap_or_default();
            let disk = if config.persistent_cache {
                "on"
            } else {
                "off"
            };
            let shadows = if config.no_shadows { "on" } else { "off" };
            notes.insert(
                0,
                format!(
                    "config: loaded {} (texture_cache_budget_mb={}, anisotropy={}, persistent_cache={disk}, persistent_cache_budget_mb={}, no_shadows={shadows}{diag})",
                    path.display(),
                    config.texture_cache_budget_mb,
                    config.anisotropy,
                    config.persistent_cache_budget_mb
                ),
            );
            (config, notes)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
            DovahConfig::default(),
            vec![format!(
                "config: no {} (defaults: texture_cache_budget_mb={}, anisotropy={}, persistent_cache=off, persistent_cache_budget_mb=0, no_shadows=off)",
                path.display(),
                DEFAULT_TEXTURE_CACHE_BUDGET_MB,
                DEFAULT_ANISOTROPY
            )],
        ),
        Err(e) => (
            DovahConfig::default(),
            vec![format!(
                "config: cannot read {} ({e}); using defaults",
                path.display()
            )],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_measurement_values() {
        let config = DovahConfig::default();
        assert_eq!(config.texture_cache_budget_mb, 4096);
        assert_eq!(config.anisotropy, 4);
        assert_eq!(config.render_diag, None, "no diagnostic by default");
        assert_eq!(config.texture_cache_budget_bytes(), 4096 * 1024 * 1024);
        assert!(!config.persistent_cache, "disk cache off by default");
        assert_eq!(config.persistent_cache_budget_mb, 0, "no default disk budget");
        assert_eq!(config.persistent_cache_budget_bytes(), 0);
        assert!(!config.no_shadows, "shadows on by default");
        assert_eq!(
            BASELINE_TEXTURE_CACHE_BUDGET_MB * 1024 * 1024,
            1u64 << 30,
            "the 1024 MB baseline is exactly the old 1 GiB bound"
        );
    }

    #[test]
    fn parse_no_shadows_key() {
        let (config, notes) = parse_contents("no_shadows=on\n");
        assert!(config.no_shadows);
        assert!(notes.is_empty(), "a clean file yields no notes");
        let (config, _) = parse_contents("no_shadows=off\n");
        assert!(!config.no_shadows);
        // A typo must not silently kill shadows.
        let (config, notes) = parse_contents("no_shadows=yes\n");
        assert!(!config.no_shadows, "bad toggle keeps shadows on");
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("not on/off"));
    }

    #[test]
    fn parse_persistent_cache_keys() {
        let (config, notes) = parse_contents(
            "persistent_cache=on\npersistent_cache_budget_mb=4096\n",
        );
        assert!(config.persistent_cache);
        assert_eq!(config.persistent_cache_budget_mb, 4096);
        assert_eq!(config.persistent_cache_budget_bytes(), 4096 * 1024 * 1024);
        assert!(notes.is_empty(), "a clean file yields no notes");
        let (config, _) = parse_contents("persistent_cache=off\n");
        assert!(!config.persistent_cache);
    }

    #[test]
    fn parse_persistent_cache_rejects_bad_values() {
        // A typo must not silently enable the cache.
        let (config, notes) = parse_contents("persistent_cache=yes\n");
        assert!(!config.persistent_cache, "bad toggle keeps off");
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("not on/off"));
        let (config, notes) =
            parse_contents("persistent_cache_budget_mb=lots\n");
        assert_eq!(config.persistent_cache_budget_mb, 0, "default kept");
        assert_eq!(notes.len(), 1);
        // The ceiling is a typo guard; 0 is valid (disabled).
        let (config, notes) =
            parse_contents("persistent_cache_budget_mb=99999\n");
        assert_eq!(config.persistent_cache_budget_mb, 16384, "clamped to the ceiling");
        assert_eq!(notes.len(), 1);
        let (config, notes) = parse_contents("persistent_cache_budget_mb=0\n");
        assert_eq!(config.persistent_cache_budget_mb, 0, "0 is valid (disabled)");
        assert!(notes.is_empty(), "0 needs no clamp note");
    }

    #[test]
    fn parse_render_diag_key_stores_raw_value() {
        // Stored raw; the caller parses it (an unknown value is
        // ignored with a note there, never a hard error here).
        let (config, notes) = parse_contents("render_diag=flame-opaque\n");
        assert_eq!(config.render_diag.as_deref(), Some("flame-opaque"));
        assert!(notes.is_empty(), "a known key yields no notes");
        let (config, notes) = parse_contents("render_diag=bogus-mode\n");
        assert_eq!(config.render_diag.as_deref(), Some("bogus-mode"));
        assert!(notes.is_empty(), "validation is the caller's job");
        let (config, _) = parse_contents("anisotropy=1\n");
        assert_eq!(config.render_diag, None, "unset key stays None");
    }

    #[test]
    fn parse_full_file() {
        let (config, notes) = parse_contents(
            "# Riverwood A/B baseline\ntexture_cache_budget_mb=1024\nanisotropy=1\n",
        );
        assert_eq!(config.texture_cache_budget_mb, 1024);
        assert_eq!(config.anisotropy, 1);
        assert!(notes.is_empty(), "a clean file yields no notes");
    }

    #[test]
    fn parse_partial_file_keeps_other_default() {
        let (config, _) = parse_contents("texture_cache_budget_mb=2048\n");
        assert_eq!(config.texture_cache_budget_mb, 2048);
        assert_eq!(config.anisotropy, 4, "unset keys keep defaults");
    }

    #[test]
    fn parse_ignores_comments_blanks_and_whitespace() {
        let (config, notes) = parse_contents(
            "\n  # a comment\n\n  texture_cache_budget_mb  =  1024  \n\tanisotropy\t=\t1\t\n",
        );
        assert_eq!(config.texture_cache_budget_mb, 1024);
        assert_eq!(config.anisotropy, 1);
        assert!(notes.is_empty());
    }

    #[test]
    fn parse_ignores_malformed_and_unknown_lines() {
        let (config, notes) = parse_contents(
            "this line has no equals\ntexture_cache_budget_mb=1024\nbogus_key=7\n",
        );
        assert_eq!(config.texture_cache_budget_mb, 1024);
        assert_eq!(notes.len(), 2, "one note per ignored line");
        assert!(notes[0].contains("no '='"));
        assert!(notes[1].contains("unknown key 'bogus_key'"));
    }

    #[test]
    fn parse_rejects_non_numeric_values() {
        let (config, notes) = parse_contents("texture_cache_budget_mb=lots\nanisotropy=high\n");
        assert_eq!(config.texture_cache_budget_mb, 4096, "default kept");
        assert_eq!(config.anisotropy, 4, "default kept");
        assert_eq!(notes.len(), 2);
    }

    #[test]
    fn parse_clamps_out_of_range_values() {
        let (config, notes) = parse_contents(
            "texture_cache_budget_mb=0\nanisotropy=99\n",
        );
        assert_eq!(config.texture_cache_budget_mb, 256, "clamped to the floor");
        assert_eq!(config.anisotropy, 16, "clamped to the ceiling");
        assert_eq!(notes.len(), 2);
        let (config, _) = parse_contents("texture_cache_budget_mb=99999\nanisotropy=0\n");
        assert_eq!(config.texture_cache_budget_mb, 8192, "clamped to the ceiling");
        assert_eq!(config.anisotropy, 1, "clamped to the floor");
    }

    #[test]
    fn load_missing_file_yields_defaults() {
        let (config, notes) = load(Path::new("/nonexistent/dovah-config-test-dir"));
        assert_eq!(config, DovahConfig::default());
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("no "));
        assert!(notes[0].contains("defaults"));
    }

    #[test]
    fn load_reads_a_real_file() {
        let dir = std::env::temp_dir().join("dovah-config-test-load");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(
            dir.join("dovahengine.cfg"),
            "texture_cache_budget_mb=1024\nanisotropy=1\n",
        )
        .expect("write config");
        let (config, notes) = load(&dir);
        assert_eq!(config.texture_cache_budget_mb, 1024);
        assert_eq!(config.anisotropy, 1);
        assert!(notes[0].contains("loaded"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
