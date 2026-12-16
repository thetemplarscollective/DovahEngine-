//! `ruffle-harness` binary (M1): load `hudmenu.gfx`, drive it with
//! stub game data, capture frames as PNGs.
//!
//! Usage: `ruffle-harness [swf] [fontlib] [out-dir] [total-frames] [mode]
//! [width] [height] [scale-factor] [scale-mode]`
//!
//! * `width`/`height` — viewport device pixels (default
//!   1280x720); `scale-factor` — device px per stage unit
//!   (default 1.0); `scale-mode` — `showall` (default),
//!   `noscale`, `noborder`, `exactfit`. The v0.4.38 menu
//!   sizing probe: phone aspect is 2340x1080; NoScale at
//!   factor 2.0 gives a 1170x540 logical stage.
//!
//! * `swf` — default `interface-extract/study/hudmenu.gfx`
//! * `fontlib` — default
//!   `interface-extract/tools/ruffle-test/gfxfontlib.swf`
//! * `out-dir` — default `screenshots`
//! * `total-frames` — default 60. Longer runs (e.g. 250) probe
//!   slow timeline animations (the meter/location fade-ins span
//!   170–200 SWF frames).
//! * `mode` — `demo` (default), `probe`, `loc`, `jump`, `force`, `upd`,
//!   `inventory`, or `dialogue`: `probe` jumps the meter/location clips to mid-timeline frames
//!   after the drive, to tell a timeline-advancement fault from a
//!   content fault; `loc` drives ONLY `SetLocationName` (isolates
//!   the location name); `jump` runs `InitExtensions` + the probe
//!   jumps with no `Set*` calls (tests whether the probe itself
//!   works — the DEFAULT "Location" text should appear at frame
//!   85 if the jumps land); `force` drives FORCED percents
//!   (25/50/90), bypassing the `onEnterFrame` → `Update()` tween;
//!   `upd` drives unforced percents then calls each Meter's
//!   `Update()` directly 10 times (tests whether `Update` works
//!   when `onEnterFrame` is out of the loop); `inventory` drives
//!   the inventory menu with stub categories, items, and player
//!   info (M3 — use with inventorymenu.swf); `dialogue` drives
//!   the dialogue menu with canned Delphine data, then simulates
//!   a player: a topic click, a host response, neutral clicks
//!   (SkipText), the list shown again, and an ExitButton click
//!   or TAB close (M5 — use with dialoguemenu.swf).
//!   The dialogue click points default to the positions measured
//!   from the driven render (topic row 0 (1000, 450) — the list
//!   centers 4 rows in its 325px viewport, so row 0 sits ~90px
//!   below the list origin; neutral (640, 600); exit button
//!   (1245, 705) — the button sits at the stage's bottom-right,
//!   NOT below the topic list) and are overridable with
//!   `DIALOGUE_CLICK_TOPIC=x,y`, `DIALOGUE_CLICK_NEUTRAL=x,y`,
//!   and `DIALOGUE_CLICK_EXIT=x,y`; `DIALOGUE_CLOSE=tab` closes
//!   with TAB instead of the ExitButton click.
//!
//! All paths are relative to the working directory: run from the
//! workspace root (`~/workspace/dovahengine`).
//!
//! Outputs in `out-dir`:
//!
//! * `ruffle-m1-hud-nodata.png` — the HUD after settle frames, with
//!   NO game data. Should match the study's `shot-hud-fontlib.png`
//!   (real compass, "Location", subtitle lines, real font).
//! * `ruffle-m1-hud.png` — the HUD after the stub-data drive:
//!   meters visible, location "Riverwood", crosshair target
//!   "Delphine". This is the M1 proof artifact.
//!
//! The run also prints build time, per-frame timing (mean/p95/max
//! over ~60 frames), and the SWF→game call log.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use ruffle_harness::{
    summarize, Harness, HarnessConfig, MenuKey, DRIVE_FRAMES, SETTLE_FRAMES,
};

/// Total frames stepped by default, so the timing summary covers a
/// real run (~60 frames at 30 fps = ~2 s of HUD). Overridable with
/// the 4th CLI arg for long timeline probes.
const TOTAL_FRAMES: u32 = 60;

/// Capture a sequence frame every N steps, named by absolute frame
/// number — the meter/location fade-ins are timed animations, and the
/// capture point matters.
const SEQ_EVERY: u32 = 15;

/// Initialize Ruffle's `tracing` output when `RUST_LOG` is set (M3
/// diagnostic). Without a subscriber, Ruffle's loader logs
/// (`Loading imported movie`, preload results, fetch errors) go
/// nowhere — the harness needs them to see why a menu's import
/// chain stalls. The level is the value itself (`debug`, `info`,
/// ...); a `target=level` form takes the level after the last `=`,
/// and anything unparsable falls back to DEBUG. Off by default so
/// normal runs stay clean, and logs go to stderr so stdout keeps
/// the harness's own output.
fn init_tracing() {
    let Ok(level) = std::env::var("RUST_LOG") else {
        return;
    };
    let level = level.rsplit('=').next().unwrap_or("debug");
    let max_level = match level.to_ascii_lowercase().as_str() {
        "trace" => tracing::Level::TRACE,
        "info" => tracing::Level::INFO,
        "warn" => tracing::Level::WARN,
        "error" => tracing::Level::ERROR,
        _ => tracing::Level::DEBUG,
    };
    let _ = tracing_subscriber::fmt()
        .with_max_level(max_level)
        .with_writer(std::io::stderr)
        .try_init();
}

/// Parse a dialogue click point from an env var (`"x,y"` in
/// stage coordinates), falling back to `default` on a missing
/// or unparsable value.
fn click_point(var: &str, default: (f64, f64)) -> (f64, f64) {
    let Ok(value) = std::env::var(var) else {
        return default;
    };
    let mut parts = value.split(',');
    let x = parts.next().and_then(|s| s.trim().parse().ok());
    let y = parts.next().and_then(|s| s.trim().parse().ok());
    match (x, y) {
        (Some(x), Some(y)) => (x, y),
        _ => default,
    }
}

/// Print the SWF→game call log so far, labelled with the
/// dialogue script step that just ran.
fn dump_provider_calls(harness: &Harness, label: &str) {
    let state = harness.provider_state();
    let state = state.lock().expect("provider state lock");
    println!("provider calls {label} ({} total):", state.calls.len());
    for call in &state.calls {
        println!("  {}({} args) {:?}", call.name, call.args.len(), call.args);
    }
}

fn run() -> Result<(), String> {
    init_tracing();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let swf = args
        .first()
        .cloned()
        .unwrap_or_else(|| "interface-extract/study/hudmenu.gfx".to_string());
    let fontlib = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "interface-extract/tools/ruffle-test/gfxfontlib.swf".to_string());
    let out_dir = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "screenshots".to_string());
    let total_frames: u32 = args
        .get(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(TOTAL_FRAMES)
        .max(SETTLE_FRAMES + DRIVE_FRAMES + 1);
    let mode: &str = args.get(4).map(|s| s.as_str()).unwrap_or("demo");

    let mut config = HarnessConfig::new(PathBuf::from(&swf), PathBuf::from(&fontlib));
    if let Some(w) = args.get(5).and_then(|s| s.parse().ok()) {
        config.width = w;
    }
    if let Some(h) = args.get(6).and_then(|s| s.parse().ok()) {
        config.height = h;
    }
    if let Some(sf) = args.get(7).and_then(|s| s.parse().ok()) {
        config.scale_factor = sf;
    }
    if let Some(sm) = args.get(8) {
        config.scale_mode = match sm.as_str() {
            "noscale" => ruffle_harness::StageScaleMode::NoScale,
            "noborder" => ruffle_harness::StageScaleMode::NoBorder,
            "exactfit" => ruffle_harness::StageScaleMode::ExactFit,
            _ => ruffle_harness::StageScaleMode::ShowAll,
        };
    }
    if let Some(al) = args.get(9) {
        config.align = match al.as_str() {
            "topleft" => ruffle_harness::StageAlign::LEFT | ruffle_harness::StageAlign::TOP,
            _ => ruffle_harness::StageAlign::empty(),
        };
    }
    println!(
        "viewport: {}x{} scale_factor={} scale_mode={:?} align={:?} (logical {:.0}x{:.0})",
        config.width,
        config.height,
        config.scale_factor,
        config.scale_mode,
        config.align,
        config.width as f64 / config.scale_factor,
        config.height as f64 / config.scale_factor,
    );
    println!("ruffle-harness M1: swf={swf} fontlib={fontlib} out={out_dir}");

    let started = Instant::now();
    let mut harness = Harness::new(&config).map_err(|e| e.to_string())?;
    println!("player built in {:.2}s", started.elapsed().as_secs_f64());

    let mut timings = Vec::with_capacity(TOTAL_FRAMES as usize);

    // Settle: frame-1 scripts run, the fontlib import completes.
    for _ in 0..SETTLE_FRAMES {
        timings.push(harness.step());
    }
    let nodata_name = if mode == "dialogue" {
        "ruffle-m5-dialogue-nodata.png"
    } else {
        "ruffle-m1-hud-nodata.png"
    };
    let nodata_path = PathBuf::from(&out_dir).join(nodata_name);
    match harness.capture() {
        Some(image) => {
            image.save(&nodata_path).map_err(|e| e.to_string())?;
            println!("no-data frame: {}", nodata_path.display());
        }
        None => return Err("no frame captured after settle frames".to_string()),
    }

    // Drive with stub game data, then let the meter anims play.
    // Capture a sequence during the whole run: the meter/location
    // fade-ins are timed animations, and the capture point matters.
    //
    // In probe/jump modes, verify path resolution FIRST: a jump's
    // return value cannot tell a landed `gotoAndStop` (returns
    // Undefined) from a missing path (also Undefined), but
    // `getDepth` returns the clip's depth number on success.
    if mode == "probe" || mode == "jump" {
        for path in Harness::PROBE_CLIP_PATHS {
            let depth = harness.clip_depth(path);
            println!("  depth {path} = {depth:?}");
        }
    }
    match mode {
        "probe" => {
            println!("mode: probe (jump meter/location clips mid-timeline)");
            harness.drive_hud_probe();
        }
        "loc" => {
            println!("mode: loc (SetLocationName only)");
            harness.drive_hud_loc();
        }
        "jump" => {
            println!("mode: jump (InitExtensions + probe jumps only)");
            harness.drive_hud_jump();
        }
        "force" => {
            println!("mode: force (forced percents 25/50/90)");
            harness.drive_hud_force();
        }
        "upd" => {
            println!("mode: upd (unforced percents + direct Update calls)");
            harness.drive_hud_upd();
        }
        "inventory" => {
            println!("mode: inventory (stub categories + items + player info)");
            let injected = harness.drive_inventory_demo();
            println!("  entryList injection landed: {injected}");
            // Patch 0010 proof: read the list's selection state back
            // (the read the real ItemMenu bridge needs — ItemSelect
            // carries no index). After the drive's ShowItemsList the
            // first entry is highlighted, so selectedIndex reads 0
            // and selectedEntry is the Iron Dagger object; a bogus
            // path must read None.
            println!("  {}", harness.clip_children(""));
            println!("  {}", harness.clip_children("Menu_mc"));
            println!("  {}", harness.clip_children("Menu_mc.InventoryLists_mc"));
            let items = "Menu_mc.InventoryLists_mc.ItemsList";
            println!(
                "  get selectedIndex: {:?}",
                harness.get_clip_variable(items, "selectedIndex")
            );
            println!(
                "  get selectedEntry: {:?}",
                harness.get_clip_variable(items, "selectedEntry")
            );
            println!(
                "  get bogus path: {:?}",
                harness.get_clip_variable("Menu_mc.NoSuchClip", "selectedIndex")
            );
            // B8 rect + bottom-bar structure at this viewport
            // (v0.4.38 sizing/keycap probe).
            for path in [
                "Menu_mc.MouseRotationRect",
                "Menu_mc.BottomBar_mc",
                "Menu_mc.BottomBar_mc.Button0",
                "Menu_mc.BottomBar_mc.Button1",
                "Menu_mc.InventoryLists_mc.CategoriesListHolder",
                "Menu_mc.InventoryLists_mc.ItemsListHolder",
            ] {
                println!("  {}", harness.clip_children(path));
                for var in ["_x", "_y", "_width", "_height", "_visible", "_alpha"] {
                    println!(
                        "  get {path}.{var}: {:?}",
                        harness.get_clip_variable(path, var)
                    );
                }
            }
        }
        "dialogue" => {
            println!("mode: dialogue (canned Delphine greeting + topics)");
            let injected = harness.drive_dialogue_demo();
            println!("  ExitButton label injection landed: {injected}");
        }
        "startmenu" => {
            println!("mode: startmenu (InitExtensions + sendMenuProperties)");
            harness.drive_startmenu_demo();
            println!("  {}", harness.clip_children(""));
            for base in [
                "MenuHolder.Menu_mc",
                "MenuHolder.Menu_mc.MainList",
                "MenuHolder.Menu_mc.SaveLoadListHolder",
            ] {
                println!("  {}", harness.clip_children(base));
            }
        }
        _ => {
            harness.drive_hud_demo();
        }
    }
    // v0.4.38 sizing/keycap probe: CLIP_SET="path.var=value;..."
    // applies host clip-variable sets after the drive (Menu_mc
    // magnification, keycap-art _visible, ListBackground _alpha)
    // so one binary can trial each lever and screenshot the result.
    if let Ok(spec) = std::env::var("CLIP_SET") {
        for entry in spec.split(';').filter(|s| !s.is_empty()) {
            if let Some((lhs, raw)) = entry.split_once('=') {
                if let Some((path, var)) = lhs.rsplit_once('.') {
                    let value = if let Ok(n) = raw.parse::<f64>() {
                        ruffle_harness::Value::Number(n)
                    } else if raw == "true" || raw == "false" {
                        ruffle_harness::Value::Bool(raw == "true")
                    } else {
                        ruffle_harness::Value::String(raw.to_string())
                    };
                    let ok = harness.set_clip_variable(path, var, value);
                    println!("  CLIP_SET {path}.{var}={raw} -> {ok}");
                }
            }
        }
    }
    if let Ok(spec) = std::env::var("CLIP_GET") {
        for entry in spec.split(';').filter(|s| !s.is_empty()) {
            if let Some((path, var)) = entry.rsplit_once('.') {
                println!(
                    "  CLIP_GET {path}.{var} = {:?}",
                    harness.get_clip_variable(path, var)
                );
            }
        }
    }
    // State right after the drive (before any frame steps): did the
    // jumps land, did SetLocationName restart the location clip?
    // Inventory mode dumps the inventory clips instead of the HUD's.
    let state_paths: &[&str] = if mode == "inventory" {
        &Harness::INV_STATE_PATHS
    } else if mode == "dialogue" {
        &Harness::DIALOGUE_STATE_PATHS
    } else if mode == "startmenu" {
        &Harness::STARTMENU_STATE_PATHS
    } else {
        &Harness::STATE_PATHS
    };
    println!("clip state after drive:");
    for path in state_paths {
        println!("  {}", harness.clip_state(path));
    }
    let seq_dir = PathBuf::from(&out_dir).join("ruffle-m1-seq");
    std::fs::create_dir_all(&seq_dir).map_err(|e| e.to_string())?;
    let maybe_capture = |harness: &mut Harness| -> Result<(), String> {
        if harness.frames_stepped().is_multiple_of(SEQ_EVERY) {
            if let Some(image) = harness.capture() {
                image
                    .save(seq_dir.join(format!("seq-{:03}.png", harness.frames_stepped())))
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    };
    for _ in 0..DRIVE_FRAMES {
        timings.push(harness.step());
        maybe_capture(&mut harness)?;
    }
    println!("drive sequence: {}", seq_dir.display());
    // State after the drive frames (at capture time): where did the
    // timelines end up — playing, parked, visible?
    println!("clip state after drive frames:");
    for path in state_paths {
        println!("  {}", harness.clip_state(path));
    }
    let driven_name = if mode == "dialogue" {
        "ruffle-m5-dialogue.png"
    } else if mode == "startmenu" {
        "ruffle-startmenu.png"
    } else {
        "ruffle-m1-hud.png"
    };
    let hud_path = PathBuf::from(&out_dir).join(driven_name);
    match harness.capture() {
        Some(image) => {
            image.save(&hud_path).map_err(|e| e.to_string())?;
            println!("driven frame: {}", hud_path.display());
        }
        None => return Err("no frame captured after drive frames".to_string()),
    }

    // Dialogue mode: simulate a player through the menu. The
    // 750ms ALLOW_PROGRESS timer expired during the drive frames,
    // so the list is clickable now. The script, in the order the
    // SWF's state machine requires (DialogueMenu.as):
    //   1. click topic 1 -> the list's itemPress fires
    //      onItemSelect -> onSelectionClick -> TopicClicked.
    //   2. the host answers with the response text +
    //      NotifyVoiceReady (the SWF hides the list itself via
    //      the "topicClicked" timeline).
    //   3. click a neutral point (subtitle area) TWICE -> the
    //      menu's Mouse listener fires onItemSelect, which in
    //      TOPIC_CLICKED state calls SkipText; twice because
    //      onMouseDown has a %2 double-execution guard (in
    //      Scaleform the listener fires twice per click, so
    //      every second execution is skipped — in Ruffle it may
    //      fire once, which would drop every other click).
    //      The host answers SkipText by showing the list again.
    //   4. click the ExitButton (or press TAB when
    //      DIALOGUE_CLOSE=tab) -> onCancelPress -> StartHideMenu
    //      -> CloseMenu.
    // The provider log is dumped after each step so a missing
    // call is diagnosable. Click points default to the positions
    // measured from the driven render and are overridable via
    // env (see the header doc).
    if mode == "dialogue" {
        let topic_click = click_point("DIALOGUE_CLICK_TOPIC", (1000.0, 450.0));
        let neutral_click = click_point("DIALOGUE_CLICK_NEUTRAL", (640.0, 600.0));
        let exit_click = click_point("DIALOGUE_CLICK_EXIT", (1245.0, 705.0));
        let close_mode = std::env::var("DIALOGUE_CLOSE").unwrap_or_default();
        let close_with_tab = close_mode == "tab";
        let close_with_enter = close_mode == "enter";
        let close_desc = if close_with_tab {
            "with TAB".to_string()
        } else if close_with_enter {
            // KEY-PATH DIAGNOSTIC: ENTER in the list state
            // re-triggers the selected topic (a second
            // TopicClicked) — it proves key delivery even when
            // TAB's path-walk fails, and it does NOT close.
            "with ENTER (diagnostic)".to_string()
        } else {
            format!("click exit {exit_click:?}")
        };
        println!(
            "dialogue script: click topic {topic_click:?}, neutral {neutral_click:?} x2, close {close_desc}"
        );
        harness.click(topic_click.0, topic_click.1);
        for _ in 0..15 {
            timings.push(harness.step());
        }
        dump_provider_calls(&harness, "after topic click");
        // The host's answer to TopicClicked: show the response
        // text and restart the voice timer.
        harness.call(
            "ShowDialogueText",
            vec!["This is the Sleeping Giant Inn. Best beds in Riverwood.".into()],
        );
        harness.call("NotifyVoiceReady", vec![]);
        for _ in 0..30 {
            timings.push(harness.step());
        }
        let response_path = PathBuf::from(&out_dir).join("ruffle-m5-dialogue-response.png");
        match harness.capture() {
            Some(image) => {
                image.save(&response_path).map_err(|e| e.to_string())?;
                println!("response frame: {}", response_path.display());
            }
            None => return Err("no frame captured after topic click".to_string()),
        }
        harness.click(neutral_click.0, neutral_click.1);
        for _ in 0..15 {
            timings.push(harness.step());
        }
        harness.click(neutral_click.0, neutral_click.1);
        for _ in 0..15 {
            timings.push(harness.step());
        }
        dump_provider_calls(&harness, "after neutral clicks");
        // The host's answer to SkipText: show the topic list
        // again (state TOPIC_CLICKED re-enters the list) AND
        // re-arm progress — SkipText clears bAllowProgress, and
        // ShowDialogueList does NOT re-enable it, so without a
        // fresh NotifyVoiceReady no later topic click or ENTER
        // would ever fire (the SWF never re-enables progress on
        // its own; the host owns the 750ms timer).
        harness.call("ShowDialogueList", vec![true.into(), false.into()]);
        harness.call("NotifyVoiceReady", vec![]);
        for _ in 0..30 {
            timings.push(harness.step());
        }
        let list_again_path = PathBuf::from(&out_dir).join("ruffle-m5-dialogue-list-again.png");
        match harness.capture() {
            Some(image) => {
                image.save(&list_again_path).map_err(|e| e.to_string())?;
                println!("list-again frame: {}", list_again_path.display());
            }
            None => return Err("no frame captured after list re-show".to_string()),
        }
        if close_with_tab {
            harness.press_key(MenuKey::Tab);
        } else if close_with_enter {
            harness.press_key(MenuKey::Enter);
        } else {
            harness.click(exit_click.0, exit_click.1);
        }
        for _ in 0..30 {
            timings.push(harness.step());
        }
        dump_provider_calls(&harness, "after close");
        let exit_path = PathBuf::from(&out_dir).join("ruffle-m5-dialogue-exit.png");
        match harness.capture() {
            Some(image) => {
                image.save(&exit_path).map_err(|e| e.to_string())?;
                println!("exit frame: {}", exit_path.display());
            }
            None => return Err("no frame captured after exit click".to_string()),
        }
        println!("clip state after dialogue script:");
        for path in state_paths {
            println!("  {}", harness.clip_state(path));
        }
    }

    // Keep stepping to total_frames for a real timing sample
    // (meters fade out on the SWF's own timer during these).
    while harness.frames_stepped() < total_frames {
        timings.push(harness.step());
        maybe_capture(&mut harness)?;
    }

    let summary = summarize(&timings);
    let steady = summarize(&timings[SETTLE_FRAMES as usize..]);
    println!(
        "timing all {} frames: run mean {:.2}ms p95 {:.2}ms max {:.2}ms | render mean {:.2}ms max {:.2}ms",
        summary.frames,
        summary.run_mean_ms,
        summary.run_p95_ms,
        summary.run_max_ms,
        summary.render_mean_ms,
        summary.render_max_ms
    );
    println!(
        "timing steady-state {} frames: run mean {:.2}ms p95 {:.2}ms max {:.2}ms | render mean {:.2}ms max {:.2}ms",
        steady.frames,
        steady.run_mean_ms,
        steady.run_p95_ms,
        steady.run_max_ms,
        steady.render_mean_ms,
        steady.render_max_ms
    );

    let state = harness.provider_state();
    let state = state.lock().expect("provider state lock");
    println!(
        "provider: {} SWF→game calls, {} responds sent, callbacks: {:?}",
        state.calls.len(),
        state.responds_sent,
        state.callbacks_available
    );
    for call in &state.calls {
        println!("  {}({} args) {:?}", call.name, call.args.len(), call.args);
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruffle-harness: error: {e}");
            ExitCode::FAILURE
        }
    }
}
