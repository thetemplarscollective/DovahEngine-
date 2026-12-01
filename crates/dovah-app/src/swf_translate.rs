//! B2 — load-time SWF string-table rewrite (Church's
//! menus audit; M5 handoff's "General B2" recommendation).
//!
//! Vanilla Skyrim resolves the menus' `$TOKEN` strings
//! through the GFx translator, backed by
//! `interface/translate_english.txt`. Ruffle has no
//! translator hook and the SWF's bundled
//! `gfx.utils.Locale.getTranslatedString` returns its
//! input unchanged, so without this every static menu
//! string renders as its raw token (`$ChangeUser` on
//! the start menu's bottom bar was the §208 demo's
//! visible proof). The dialogue menu got away with
//! injecting its ONE token via a clip variable; menus
//! carry dozens, so the host rewrites the SWF's string
//! constants at load instead. The files on disk are
//! never modified — the rewrite happens on the bytes
//! in memory between the archive read and the player.
//!
//! What is rewritten (AVM1 SWFs only, which is every
//! menu file in the game):
//! * `ActionConstantPool` (0x88) strings in DoAction
//!   (12) and DoInitAction (59) tags — the AS literals.
//! * Inline string values in `ActionPush` (0x96)
//!   records (type 0), which bypass the pool.
//! * The initial text of DefineEditText (37) tags.
//! * Action streams nested where the format hides
//!   them: inside DefineSprite (39) tag streams, in
//!   PlaceObject2/3 (26/70) ClipActions records (the
//!   start menu's `$ChangeUser` button labelID lives
//!   in a sprite's clip action, on(construct)), and
//!   in DefineButton2 (34) condition actions.
//! Every other tag and record is copied byte-exact;
//! tag lengths are recomputed. Pool indices and counts
//! never change — only string contents. The place and
//! button handlers fall back to a verbatim copy of
//! just their tag if their internal parse fails.
//!
//! Replacement rule (measured against the real Patch
//! startmenu.swf + table, §215: 53 of 81 $-candidates
//! covered): at each `$` in a string, the LONGEST table
//! key matching at that position wins, provided the
//! byte after the key is not `[A-Za-z0-9_]` (end of
//! string also matches). Strings whose `$` starts no
//! table key — font names like `$EverywhereFont`,
//! runtime-concatenated prefixes like `$CreateAcct_`,
//! binary noise — pass through untouched. Replacement
//! values are not rescanned.
//!
//! Failure posture: any structural surprise returns
//! `Err` and the caller falls back to the unrewritten
//! bytes (the menu still boots, tokens raw) — a
//! translation nicety must never block the menu.

use std::io::Read;

/// Parse `translate_english.txt`: UTF-16 (BOM-sniffed,
/// LE in practice) or UTF-8 text of `$KEY<TAB>value`
/// lines. Keys are case-sensitive and may contain
/// spaces and whole sentences. Duplicate keys keep the
/// first occurrence. Returns the pairs sorted by key
/// length descending, ready for longest-match scans.
pub fn parse_translate_table(bytes: &[u8]) -> Vec<(String, String)> {
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let mut pairs: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some((key, value)) = line.split_once('\t') else {
            continue;
        };
        if !key.starts_with('$') || key.len() < 2 {
            continue;
        }
        if pairs.iter().any(|(k, _)| k == key) {
            continue;
        }
        pairs.push((key.to_string(), value.to_string()));
    }
    pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    pairs
}

fn is_key_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Translate one string's `$TOKEN`s per the rule in
/// the module docs. Returns the input unchanged when
/// nothing matches.
pub fn translate_string(s: &str, table: &[(String, String)]) -> String {
    if !s.contains('$') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            let rest = &s[i..];
            let mut replaced = false;
            for (key, value) in table {
                if rest.starts_with(key.as_str()) {
                    let after = rest.as_bytes().get(key.len());
                    if after.is_none() || !is_key_char(*after.unwrap()) {
                        out.push_str(value);
                        i += key.len();
                        replaced = true;
                        break;
                    }
                }
            }
            if replaced {
                continue;
            }
        }
        // Copy one UTF-8 char verbatim.
        let ch_len = utf8_len(bytes[i]);
        out.push_str(&s[i..i + ch_len]);
        i += ch_len;
    }
    out
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

/// Count of strings changed by a rewrite (diagnostics).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RewriteStats {
    pub pool_strings_changed: usize,
    pub push_strings_changed: usize,
    pub edit_texts_changed: usize,
}

/// Rewrite a whole SWF (CWS or FWS bytes) per the
/// module docs. The output is always FWS (uncompressed)
/// with a corrected total length.
pub fn rewrite_swf_strings(
    swf: &[u8],
    table: &[(String, String)],
) -> Result<(Vec<u8>, RewriteStats), String> {
    if swf.len() < 8 {
        return Err("swf too short".into());
    }
    let version = swf[3];
    let body: Vec<u8> = match &swf[0..3] {
        b"FWS" => swf[8..].to_vec(),
        b"CWS" => {
            let mut decoder = flate2::read::ZlibDecoder::new(&swf[8..]);
            let mut out = Vec::new();
            decoder
                .read_to_end(&mut out)
                .map_err(|e| format!("swf zlib decompress: {e}"))?;
            out
        }
        _ => return Err("not an FWS/CWS swf".into()),
    };
    // Header: RECT (bit-packed, byte-aligned at its end)
    // + frame rate u16 + frame count u16, copied verbatim.
    if body.is_empty() {
        return Err("swf body empty".into());
    }
    let nbits = (body[0] >> 3) as usize;
    let rect_len = (5 + 4 * nbits).div_ceil(8);
    let header_len = rect_len + 4;
    if body.len() < header_len {
        return Err("swf body shorter than its header".into());
    }
    let mut stats = RewriteStats::default();
    let mut out_body: Vec<u8> = Vec::with_capacity(body.len());
    out_body.extend_from_slice(&body[..header_len]);
    out_body.extend_from_slice(&rewrite_tag_stream(
        &body[header_len..],
        table,
        &mut stats,
    )?);
    let mut out = Vec::with_capacity(8 + out_body.len());
    out.extend_from_slice(b"FWS");
    out.push(version);
    out.extend_from_slice(&((8 + out_body.len()) as u32).to_le_bytes());
    out.extend_from_slice(&out_body);
    Ok((out, stats))
}

/// MSB-first bit reader for the SWF's bit-packed
/// geometry fields (RECT / MATRIX / CXFORM).
struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }
    fn read_bits(&mut self, n: usize) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..n {
            let byte = self
                .data
                .get(self.bit_pos / 8)
                .ok_or_else(|| "bit reader overrun".to_string())?;
            let bit = (byte >> (7 - (self.bit_pos % 8))) & 1;
            value = (value << 1) | bit as u32;
            self.bit_pos += 1;
        }
        Ok(value)
    }
    fn read_bit(&mut self) -> Result<bool, String> {
        Ok(self.read_bits(1)? == 1)
    }
    fn byte_pos(&self) -> usize {
        self.bit_pos.div_ceil(8)
    }
    fn align_byte(&mut self) {
        self.bit_pos = self.byte_pos() * 8;
    }
}

fn skip_matrix(br: &mut BitReader) -> Result<(), String> {
    if br.read_bit()? {
        let n = br.read_bits(5)? as usize;
        br.read_bits(n)?;
        br.read_bits(n)?;
    }
    if br.read_bit()? {
        let n = br.read_bits(5)? as usize;
        br.read_bits(n)?;
        br.read_bits(n)?;
    }
    let n = br.read_bits(5)? as usize;
    br.read_bits(n)?;
    br.read_bits(n)?;
    br.align_byte();
    Ok(())
}

fn skip_cxform_alpha(br: &mut BitReader) -> Result<(), String> {
    let has_add = br.read_bit()?;
    let has_mult = br.read_bit()?;
    let n = br.read_bits(4)? as usize;
    if has_mult {
        for _ in 0..4 {
            br.read_bits(n)?;
        }
    }
    if has_add {
        for _ in 0..4 {
            br.read_bits(n)?;
        }
    }
    br.align_byte();
    Ok(())
}

/// Skip a SurfaceFilterList (button records, PO3).
fn skip_filter_list(data: &[u8], mut pos: usize) -> Result<usize, String> {
    if pos + 2 > data.len() {
        return Err("filter list truncated".into());
    }
    let count = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
    pos += 2;
    for _ in 0..count {
        if pos >= data.len() {
            return Err("filter truncated".into());
        }
        let ty = data[pos];
        pos += 1;
        let fixed: usize = match ty {
            0 => 21, // DropShadow: RGBA + 4×f32 + flags.
            1 => 9,  // Blur: 2×f32 + passes.
            2 => 15, // Glow: RGBA + 2×f32 + fixed8 + flags.
            3 => 27, // Bevel: 2×RGBA + 4×f32 + fixed8 + flags.
            6 => 80, // ColorMatrix: 20×f32.
            4 | 7 => {
                // GradientGlow/Bevel: gradient + blur/angle/
                // distance + strength + flags.
                if pos >= data.len() {
                    return Err("gradient filter truncated".into());
                }
                let stops = data[pos] as usize;
                1 + stops * 5 + 16 + 2 + 1
            }
            5 => {
                // Convolution: matrix dims + divisor + bias +
                // matrix + default color + flags.
                if pos + 2 > data.len() {
                    return Err("convolution filter truncated".into());
                }
                let cells = (data[pos] * data[pos + 1]) as usize;
                2 + 8 + cells * 4 + 4 + 1
            }
            _ => return Err(format!("unknown filter type {ty}")),
        };
        if pos + fixed > data.len() {
            return Err("filter overruns tag".into());
        }
        pos += fixed;
    }
    Ok(pos)
}

/// Rewrite one tag stream (a whole movie body after its
/// header, or a DefineSprite's nested stream). Handled
/// tags dispatch to their rewriters; the place-object
/// and button handlers — whose internal layouts are the
/// most intricate — fall back to a verbatim copy of
/// just that tag if their parse fails, so one surprise
/// there cannot cost the whole translation.
fn rewrite_tag_stream(
    data: &[u8],
    table: &[(String, String)],
    stats: &mut RewriteStats,
) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut pos = 0;
    while pos < data.len() {
        if pos + 2 > data.len() {
            return Err("truncated tag header".into());
        }
        let tag_word = u16::from_le_bytes([data[pos], data[pos + 1]]);
        let code = tag_word >> 6;
        let short_len = (tag_word & 0x3F) as usize;
        let (data_start, data_len) = if short_len == 0x3F {
            if pos + 6 > data.len() {
                return Err("truncated long tag header".into());
            }
            let len =
                u32::from_le_bytes([data[pos + 2], data[pos + 3], data[pos + 4], data[pos + 5]])
                    as usize;
            (pos + 6, len)
        } else {
            (pos + 2, short_len)
        };
        if data_start + data_len > data.len() {
            return Err("tag overruns stream".into());
        }
        let tag = &data[data_start..data_start + data_len];
        let rewritten = match code {
            12 => rewrite_action_tag(tag, 0, table, stats)?,
            // DoInitAction: a u16 sprite id precedes the
            // action records; it is copied verbatim.
            59 => rewrite_action_tag(tag, 2, table, stats)?,
            37 => rewrite_edit_text_tag(tag, table, stats)?,
            // DefineSprite: id + frame count, then a
            // nested tag stream.
            39 => {
                if tag.len() < 4 {
                    return Err("sprite tag too short".into());
                }
                let mut sprite = Vec::with_capacity(tag.len());
                sprite.extend_from_slice(&tag[..4]);
                sprite.extend_from_slice(&rewrite_tag_stream(&tag[4..], table, stats)?);
                sprite
            }
            26 => rewrite_place_object(tag, false, table, stats)
                .unwrap_or_else(|_| tag.to_vec()),
            70 => rewrite_place_object(tag, true, table, stats)
                .unwrap_or_else(|_| tag.to_vec()),
            34 => rewrite_button2(tag, table, stats).unwrap_or_else(|_| tag.to_vec()),
            _ => tag.to_vec(),
        };
        if rewritten.len() < 0x3F {
            out.extend_from_slice(&((code << 6) | rewritten.len() as u16).to_le_bytes());
        } else {
            out.extend_from_slice(&((code << 6) | 0x3F).to_le_bytes());
            out.extend_from_slice(&(rewritten.len() as u32).to_le_bytes());
        }
        out.extend_from_slice(&rewritten);
        pos = data_start + data_len;
        if code == 0 {
            break; // End tag.
        }
    }
    Ok(out)
}

/// ClipActions block (PlaceObject2/3 tail): reserved
/// u16, all-event flags u32, then records of
/// (event flags u32, record size u32, [key code u8],
/// action bytes), closed by a zero-flags record.
/// Each record's action bytes are rewritten.
fn rewrite_clip_actions(
    data: &[u8],
    table: &[(String, String)],
    stats: &mut RewriteStats,
) -> Result<Vec<u8>, String> {
    const KEY_PRESS: u32 = 0x0002_0000;
    if data.len() < 6 {
        return Err("clip actions too short".into());
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[..6]);
    let mut pos = 6;
    loop {
        if pos + 4 > data.len() {
            return Err("clip action record truncated".into());
        }
        let flags = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
        if flags == 0 {
            out.extend_from_slice(&data[pos..pos + 4]);
            break;
        }
        if pos + 8 > data.len() {
            return Err("clip action record truncated".into());
        }
        let size = u32::from_le_bytes([
            data[pos + 4],
            data[pos + 5],
            data[pos + 6],
            data[pos + 7],
        ]) as usize;
        if pos + 8 + size > data.len() {
            return Err("clip action record overruns tag".into());
        }
        let record = &data[pos + 8..pos + 8 + size];
        let (key_len, actions) = if flags & KEY_PRESS != 0 {
            if record.is_empty() {
                return Err("key-press record without a key code".into());
            }
            (1, &record[1..])
        } else {
            (0, record)
        };
        let rewritten = rewrite_action_tag(actions, 0, table, stats)?;
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&((key_len + rewritten.len()) as u32).to_le_bytes());
        out.extend_from_slice(&record[..key_len]);
        out.extend_from_slice(&rewritten);
        pos += 8 + size;
    }
    Ok(out)
}

/// PlaceObject2 (26) / PlaceObject3 (70): walk the
/// conditional fields to the ClipActions tail (if any)
/// and rewrite its records. Everything before the tail
/// is copied byte-exact.
///
/// Header sizes differ by version (SWF spec): PO2 has
/// ONE flag byte, PO3 has TWO. The first version of this
/// walk read two for both, starting every PO2 walk one
/// byte late; the drift usually self-compensated (the
/// name cstring re-anchors at its NUL), but on the two
/// PlaceObject2 tags placing the save panel's Select
/// buttons the drifted name read hit a non-UTF-8 byte,
/// the strict check failed, and the per-tag fallback
/// copied those tags verbatim — the panel's "$Select"
/// label survived untranslated (§222, Church's proof:
/// his replica of the buggy walk reproduces the app's
/// logged 44 pool + 10 push stats exactly; the fixed
/// walk yields 12 pushes).
fn rewrite_place_object(
    data: &[u8],
    is3: bool,
    table: &[(String, String)],
    stats: &mut RewriteStats,
) -> Result<Vec<u8>, String> {
    if data.len() < 3 || (is3 && data.len() < 4) {
        return Err("place object too short".into());
    }
    let flags1 = data[0];
    let flags2 = if is3 { data[1] } else { 0 };
    let has_clip_actions = flags1 & 0x80 != 0;
    if !has_clip_actions {
        return Ok(data.to_vec());
    }
    let has_clip_depth = flags1 & 0x40 != 0;
    let has_name = flags1 & 0x20 != 0;
    let has_ratio = flags1 & 0x10 != 0;
    let has_cxform = flags1 & 0x08 != 0;
    let has_matrix = flags1 & 0x04 != 0;
    let has_character = flags1 & 0x02 != 0;
    let mut pos = if is3 { 2 } else { 1 }; // Flags.
    pos += 2; // Depth.
    if is3 {
        let has_image = flags2 & 0x80 != 0;
        let has_class_name = flags2 & 0x40 != 0;
        if has_class_name || (has_image && has_character) {
            let (_, next) = read_cstring(data, pos)?;
            pos = next;
        }
    }
    if has_character {
        pos += 2;
    }
    if has_matrix {
        let mut br = BitReader::new(&data[pos..]);
        skip_matrix(&mut br)?;
        pos += br.byte_pos();
    }
    if has_cxform {
        let mut br = BitReader::new(&data[pos..]);
        skip_cxform_alpha(&mut br)?;
        pos += br.byte_pos();
    }
    if has_ratio {
        pos += 2;
    }
    if has_name {
        let (_, next) = read_cstring(data, pos)?;
        pos = next;
    }
    if has_clip_depth {
        pos += 2;
    }
    if is3 {
        let has_filter_list = flags2 & 0x08 != 0;
        let has_blend_mode = flags2 & 0x10 != 0;
        let has_cache = flags2 & 0x20 != 0;
        let has_bg_color = flags2 & 0x04 != 0;
        if has_filter_list {
            pos = skip_filter_list(data, pos)?;
        }
        if has_blend_mode {
            pos += 1;
        }
        if has_cache {
            pos += 1;
        }
        if has_bg_color {
            pos += 4;
        }
    }
    if pos > data.len() {
        return Err("place object fields overrun tag".into());
    }
    let rewritten = rewrite_clip_actions(&data[pos..], table, stats)?;
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[..pos]);
    out.extend_from_slice(&rewritten);
    Ok(out)
}

/// DefineButton2 (34): button records (bit-packed
/// matrix/cxform per record), then condition-action
/// records whose action bytes are rewritten.
fn rewrite_button2(
    data: &[u8],
    table: &[(String, String)],
    stats: &mut RewriteStats,
) -> Result<Vec<u8>, String> {
    if data.len() < 5 {
        return Err("button2 too short".into());
    }
    let action_offset = u16::from_le_bytes([data[3], data[4]]) as usize;
    if action_offset == 0 {
        return Ok(data.to_vec());
    }
    // Button records start at 5 and end with a 0 byte.
    let mut pos = 5;
    loop {
        if pos >= data.len() {
            return Err("button records overrun tag".into());
        }
        let rec_flags = data[pos];
        pos += 1;
        if rec_flags == 0 {
            break;
        }
        let has_blend = rec_flags & 0x20 != 0;
        let has_filters = rec_flags & 0x10 != 0;
        pos += 4; // CharacterId + Depth.
        let mut br = BitReader::new(&data[pos..]);
        skip_matrix(&mut br)?;
        pos += br.byte_pos();
        let mut br = BitReader::new(&data[pos..]);
        skip_cxform_alpha(&mut br)?;
        pos += br.byte_pos();
        if has_filters {
            pos = skip_filter_list(data, pos)?;
        }
        if has_blend {
            pos += 1;
        }
    }
    // The action records begin at the declared offset
    // (counted from the ActionOffset field itself).
    let actions_start = 3 + action_offset;
    if actions_start != pos || actions_start > data.len() {
        return Err("button action offset disagrees with the record walk".into());
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[..actions_start]);
    let mut pos = actions_start;
    while pos < data.len() {
        if pos + 2 > data.len() {
            return Err("button action record truncated".into());
        }
        let size = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        let record_end = if size == 0 { data.len() } else { pos + size };
        if record_end < pos + 4 || record_end > data.len() {
            return Err("button action record overruns tag".into());
        }
        let rewritten = rewrite_action_tag(&data[pos + 4..record_end], 0, table, stats)?;
        let new_size = 4 + rewritten.len();
        out.extend_from_slice(&(new_size as u16).to_le_bytes());
        out.extend_from_slice(&data[pos + 2..pos + 4]); // Condition flags.
        out.extend_from_slice(&rewritten);
        pos = record_end;
        if size == 0 {
            break;
        }
    }
    Ok(out)
}

/// Walk one DoAction/DoInitAction tag's action records,
/// rewriting ConstantPool and Push string payloads and
/// copying everything else byte-exact.
fn rewrite_action_tag(
    data: &[u8],
    prefix: usize,
    table: &[(String, String)],
    stats: &mut RewriteStats,
) -> Result<Vec<u8>, String> {
    if data.len() < prefix {
        return Err("action tag shorter than its prefix".into());
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[..prefix]);
    let mut pos = prefix;
    while pos < data.len() {
        let code = data[pos];
        out.push(code);
        pos += 1;
        if code == 0 {
            break; // ActionEndFlag.
        }
        if code < 0x80 {
            continue; // No payload.
        }
        if pos + 2 > data.len() {
            return Err("truncated action record".into());
        }
        let len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        if pos + 2 + len > data.len() {
            return Err("action record overruns tag".into());
        }
        let payload = &data[pos + 2..pos + 2 + len];
        let rewritten = match code {
            0x88 => rewrite_constant_pool(payload, table, stats)?,
            0x96 => rewrite_push(payload, table, stats)?,
            _ => payload.to_vec(),
        };
        out.extend_from_slice(&(rewritten.len() as u16).to_le_bytes());
        out.extend_from_slice(&rewritten);
        pos += 2 + len;
    }
    // Any trailing bytes after ActionEndFlag are copied
    // verbatim (there should be none, but fail soft).
    out.extend_from_slice(&data[pos.min(data.len())..]);
    Ok(out)
}

fn read_cstring(data: &[u8], pos: usize) -> Result<(&str, usize), String> {
    let end = data[pos..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| pos + p)
        .ok_or_else(|| "unterminated cstring".to_string())?;
    let s = std::str::from_utf8(&data[pos..end])
        .map_err(|_| "pool string is not valid utf-8".to_string())?;
    Ok((s, end + 1))
}

fn rewrite_constant_pool(
    payload: &[u8],
    table: &[(String, String)],
    stats: &mut RewriteStats,
) -> Result<Vec<u8>, String> {
    if payload.len() < 2 {
        return Err("constant pool too short".into());
    }
    let count = u16::from_le_bytes([payload[0], payload[1]]) as usize;
    let mut out = Vec::with_capacity(payload.len());
    out.extend_from_slice(&payload[..2]);
    let mut pos = 2;
    for _ in 0..count {
        let (s, next) = read_cstring(payload, pos)?;
        let translated = translate_string(s, table);
        if translated != s {
            stats.pool_strings_changed += 1;
        }
        out.extend_from_slice(translated.as_bytes());
        out.push(0);
        pos = next;
    }
    Ok(out)
}

/// ActionPush payload: a run of typed values. Only
/// type 0 (string) is rewritten; the other types are
/// fixed-width and copied.
fn rewrite_push(
    payload: &[u8],
    table: &[(String, String)],
    stats: &mut RewriteStats,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(payload.len());
    let mut pos = 0;
    while pos < payload.len() {
        let ty = payload[pos];
        out.push(ty);
        pos += 1;
        match ty {
            0 => {
                let (s, next) = read_cstring(payload, pos)?;
                let translated = translate_string(s, table);
                if translated != s {
                    stats.push_strings_changed += 1;
                }
                out.extend_from_slice(translated.as_bytes());
                out.push(0);
                pos = next;
            }
            1 | 7 => {
                // f32 / i32.
                if pos + 4 > payload.len() {
                    return Err("push value overruns record".into());
                }
                out.extend_from_slice(&payload[pos..pos + 4]);
                pos += 4;
            }
            2 | 3 => {} // null / undefined: no payload.
            4 | 5 | 8 => {
                // register / bool / pool index u8.
                if pos + 1 > payload.len() {
                    return Err("push value overruns record".into());
                }
                out.push(payload[pos]);
                pos += 1;
            }
            6 => {
                // f64.
                if pos + 8 > payload.len() {
                    return Err("push value overruns record".into());
                }
                out.extend_from_slice(&payload[pos..pos + 8]);
                pos += 8;
            }
            9 => {
                // pool index u16.
                if pos + 2 > payload.len() {
                    return Err("push value overruns record".into());
                }
                out.extend_from_slice(&payload[pos..pos + 2]);
                pos += 2;
            }
            _ => return Err(format!("unknown push value type {ty}")),
        }
    }
    Ok(out)
}

/// DefineEditText (37): locate the initial-text string
/// (present only when HasText) and rewrite it in place;
/// everything else is copied byte-exact. The field
/// layout after the bounds RECT is two flag bytes then
/// conditional fixed fields, a variable-name cstring,
/// and finally the initial-text cstring.
fn rewrite_edit_text_tag(
    data: &[u8],
    table: &[(String, String)],
    stats: &mut RewriteStats,
) -> Result<Vec<u8>, String> {
    if data.len() < 2 {
        return Err("edit text too short".into());
    }
    let mut pos = 2; // CharacterId.
    if pos >= data.len() {
        return Err("edit text truncated at bounds".into());
    }
    let nbits = (data[pos] >> 3) as usize;
    pos += (5 + 4 * nbits).div_ceil(8);
    if pos + 2 > data.len() {
        return Err("edit text truncated at flags".into());
    }
    let flags1 = data[pos];
    let flags2 = data[pos + 1];
    pos += 2;
    let has_text = flags1 & 0x80 != 0;
    let has_font = flags1 & 0x01 != 0;
    let has_text_color = flags1 & 0x04 != 0;
    let has_max_length = flags1 & 0x02 != 0;
    let has_font_class = flags2 & 0x80 != 0;
    let has_layout = flags2 & 0x20 != 0;
    if !has_text {
        return Ok(data.to_vec());
    }
    if has_font {
        pos += 2; // FontId.
    }
    if has_font_class {
        let (_, next) = read_cstring(data, pos)?;
        pos = next;
    }
    if has_font {
        pos += 2; // FontHeight.
    }
    if has_text_color {
        pos += 4; // RGBA.
    }
    if has_max_length {
        pos += 2;
    }
    if has_layout {
        pos += 9; // Align + margins + indent + leading.
    }
    // VariableName.
    let (_, next) = read_cstring(data, pos)?;
    pos = next;
    // InitialText.
    let (initial, next) = read_cstring(data, pos)?;
    let translated = translate_string(initial, table);
    if translated == initial {
        return Ok(data.to_vec());
    }
    stats.edit_texts_changed += 1;
    let mut out = Vec::with_capacity(data.len() + translated.len());
    out.extend_from_slice(&data[..pos]);
    out.extend_from_slice(translated.as_bytes());
    out.push(0);
    out.extend_from_slice(&data[next..]);
    Ok(out)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn table_of(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, val)| (k.to_string(), val.to_string()))
            .collect();
        v.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        v
    }

    #[test]
    fn parse_table_utf16le_first_wins_and_sorts() {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "$A\tAlpha\r\n$B B\tBee\n$A\tAgain\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let table = parse_translate_table(&bytes);
        assert_eq!(table.len(), 2);
        // Longest key first.
        assert_eq!(table[0].0, "$B B");
        // First occurrence of $A wins.
        assert_eq!(
            table.iter().find(|(k, _)| k == "$A").unwrap().1,
            "Alpha"
        );
    }

    #[test]
    fn translate_exact_html_suffix_and_boundaries() {
        let table = table_of(&[
            ("$ChangeUser", "Change Profile"),
            ("$Load this game?", "Load this game?"),
            ("$NEW", "NEW"),
            ("$Select", "Select"),
        ]);
        assert_eq!(
            translate_string("$ChangeUser", &table),
            "Change Profile"
        );
        // Token embedded as an HTML-string prefix.
        assert_eq!(
            translate_string("$Load this game?</font></p>", &table),
            "Load this game?</font></p>"
        );
        // Mid-string token with space boundaries.
        assert_eq!(
            translate_string("Press $Select now", &table),
            "Press Select now"
        );
        // Alphanumeric continuation is NOT a boundary.
        assert_eq!(translate_string("$NEWX", &table), "$NEWX");
        // No table key: untouched (font names live elsewhere).
        assert_eq!(
            translate_string("$EverywhereFont", &table),
            "$EverywhereFont"
        );
        assert_eq!(translate_string("plain", &table), "plain");
    }

    /// Minimal FWS: header + DoAction(pool + push) +
    /// DefineEditText + End.
    fn synthetic_swf() -> Vec<u8> {
        let mut body: Vec<u8> = Vec::new();
        // RECT: Nbits=1 -> 2 bytes; frame rate 24.0; 1 frame.
        body.extend_from_slice(&[0x08, 0x00, 0x00, 0x18, 0x01, 0x00]);
        // DoAction (12).
        let mut action: Vec<u8> = Vec::new();
        // ConstantPool: 3 strings.
        let mut pool: Vec<u8> = Vec::new();
        pool.extend_from_slice(&3u16.to_le_bytes());
        for s in ["$ChangeUser", "plain", "$EverywhereFont"] {
            pool.extend_from_slice(s.as_bytes());
            pool.push(0);
        }
        action.push(0x88);
        action.extend_from_slice(&(pool.len() as u16).to_le_bytes());
        action.extend_from_slice(&pool);
        // Push: string "$QUIT", then pool index 0 (u8).
        let mut push: Vec<u8> = Vec::new();
        push.push(0);
        push.extend_from_slice(b"$QUIT");
        push.push(0);
        push.push(8);
        push.push(0);
        action.push(0x96);
        action.extend_from_slice(&(push.len() as u16).to_le_bytes());
        action.extend_from_slice(&push);
        action.push(0); // End of actions.
        body.extend_from_slice(&((12u16 << 6) | action.len() as u16).to_le_bytes());
        body.extend_from_slice(&action);
        // DefineEditText (37): id 1, RECT, HasText|HasFont,
        // font 7, height 240, var "label", initial "$QUIT".
        let mut edit: Vec<u8> = Vec::new();
        edit.extend_from_slice(&1u16.to_le_bytes());
        edit.extend_from_slice(&[0x08, 0x00]);
        edit.push(0x81); // HasText | HasFont.
        edit.push(0x00);
        edit.extend_from_slice(&7u16.to_le_bytes());
        edit.extend_from_slice(&240u16.to_le_bytes());
        edit.extend_from_slice(b"label\0");
        edit.extend_from_slice(b"$QUIT\0");
        body.extend_from_slice(&((37u16 << 6) | edit.len() as u16).to_le_bytes());
        body.extend_from_slice(&edit);
        // End tag.
        body.extend_from_slice(&0u16.to_le_bytes());
        let mut swf = Vec::new();
        swf.extend_from_slice(b"FWS");
        swf.push(15);
        swf.extend_from_slice(&((8 + body.len()) as u32).to_le_bytes());
        swf.extend_from_slice(&body);
        swf
    }

    /// Collect every constant-pool string in a (rewritten)
    /// SWF by walking its tags with this module's parsers.
    fn collect_pool_strings(swf: &[u8]) -> Vec<String> {
        let body = &swf[8..];
        let nbits = (body[0] >> 3) as usize;
        let mut pos = (5 + 4 * nbits).div_ceil(8) + 4;
        let mut strings = Vec::new();
        while pos < body.len() {
            let word = u16::from_le_bytes([body[pos], body[pos + 1]]);
            let code = word >> 6;
            let short = (word & 0x3F) as usize;
            let (start, len) = if short == 0x3F {
                (
                    pos + 6,
                    u32::from_le_bytes([
                        body[pos + 2],
                        body[pos + 3],
                        body[pos + 4],
                        body[pos + 5],
                    ]) as usize,
                )
            } else {
                (pos + 2, short)
            };
            if code == 12 || code == 59 {
                let data = &body[start..start + len];
                // DoInitAction carries a u16 sprite id first.
                let mut p = if code == 59 { 2 } else { 0 };
                while p < data.len() {
                    let acode = data[p];
                    p += 1;
                    if acode == 0 {
                        break;
                    }
                    if acode < 0x80 {
                        continue;
                    }
                    let alen =
                        u16::from_le_bytes([data[p], data[p + 1]]) as usize;
                    if acode == 0x88 {
                        let payload = &data[p + 2..p + 2 + alen];
                        let count =
                            u16::from_le_bytes([payload[0], payload[1]]) as usize;
                        let mut q = 2;
                        for _ in 0..count {
                            let (s, next) = read_cstring(payload, q).unwrap();
                            strings.push(s.to_string());
                            q = next;
                        }
                    }
                    p += 2 + alen;
                }
            }
            pos = start + len;
            if code == 0 {
                break;
            }
        }
        strings
    }

    #[test]
    fn rewrite_synthetic_swf_all_three_sites() {
        let table = table_of(&[
            ("$ChangeUser", "Change Profile"),
            ("$QUIT", "QUIT"),
        ]);
        let (out, stats) = rewrite_swf_strings(&synthetic_swf(), &table).unwrap();
        assert_eq!(stats.pool_strings_changed, 1);
        assert_eq!(stats.push_strings_changed, 1);
        assert_eq!(stats.edit_texts_changed, 1);
        assert_eq!(&out[0..3], b"FWS");
        let declared = u32::from_le_bytes([out[4], out[5], out[6], out[7]]) as usize;
        assert_eq!(declared, out.len());
        let pool = collect_pool_strings(&out);
        assert_eq!(
            pool,
            vec![
                "Change Profile".to_string(),
                "plain".to_string(),
                "$EverywhereFont".to_string()
            ]
        );
        // The Push string and EditText initial were rewritten
        // in place: no "$QUIT" byte run remains anywhere.
        assert!(
            !out.windows(5).any(|w| w == b"$QUIT"),
            "a $QUIT literal survived the rewrite"
        );
    }

    #[test]
    fn real_startmenu_rewrite_covers_the_menu_tokens() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test-data");
        let mut provider = crate::assets::AssetProvider::new(&data_dir);
        let swf = provider
            .read_file_latest("interface/startmenu.swf")
            .expect("startmenu.swf in the game data");
        let table_bytes = provider
            .read_file_latest("interface/translate_english.txt")
            .expect("translate_english.txt in the game data");
        let table = parse_translate_table(&table_bytes);
        // Measured on Dylan's Patch.bsa copy (§215).
        assert_eq!(table.len(), 593);
        let (out, stats) = rewrite_swf_strings(&swf, &table)
            .expect("the real startmenu.swf must rewrite cleanly");
        assert!(
            stats.pool_strings_changed > 0,
            "no pool strings translated: {stats:?}"
        );
        let pool = collect_pool_strings(&out);
        assert!(
            !pool.iter().any(|s| s == "$CONTINUE"),
            "$CONTINUE survived as a pool string"
        );
        assert!(
            pool.iter().any(|s| s == "CONTINUE"),
            "the translated menu-item string is missing"
        );
        // The bottom-bar button's labelID lives in a clip
        // action inside a sprite's PlaceObject2 (§215
        // follow-up): byte-level proof it was rewritten.
        assert!(
            !out.windows(11).any(|w| w == b"$ChangeUser"),
            "the $ChangeUser literal survived somewhere in the output"
        );
        assert!(
            out.windows(14).any(|w| w == b"Change Profile"),
            "the translated Change Profile string is missing"
        );
        // Regression (§222): the save panel's Select
        // buttons are placed by PlaceObject2 tags whose
        // one-byte flag header the first walk misread as
        // two — those tags fell back to verbatim copies
        // and "$Select" reached the screen raw. With the
        // header size right, both pushes translate: the
        // measured push count is 12 (was 10) and no
        // "$Select" literal survives anywhere.
        assert_eq!(
            stats.push_strings_changed, 12,
            "expected the 10 main-list pushes + the 2 recovered Select pushes"
        );
        assert!(
            !out.windows(7).any(|w| w == b"$Select"),
            "the $Select literal survived somewhere in the output"
        );
    }

    #[test]
    fn rewrite_reaches_clip_actions_inside_sprites() {
        // A sprite holding one PlaceObject2 whose clip
        // action (on construct) carries a constant pool
        // with the button labelID "$ChangeUser".
        let table = table_of(&[("$ChangeUser", "Change Profile")]);
        let mut pool: Vec<u8> = Vec::new();
        pool.extend_from_slice(&1u16.to_le_bytes());
        pool.extend_from_slice(b"$ChangeUser\0");
        let mut actions: Vec<u8> = Vec::new();
        actions.push(0x88);
        actions.extend_from_slice(&(pool.len() as u16).to_le_bytes());
        actions.extend_from_slice(&pool);
        actions.push(0);
        // ClipActions: reserved u16, all-flags u32, one
        // record (construct = 0x0004_0000), terminator.
        let mut clip: Vec<u8> = Vec::new();
        clip.extend_from_slice(&0u16.to_le_bytes());
        clip.extend_from_slice(&0x0004_0000u32.to_le_bytes());
        clip.extend_from_slice(&0x0004_0000u32.to_le_bytes());
        clip.extend_from_slice(&(actions.len() as u32).to_le_bytes());
        clip.extend_from_slice(&actions);
        clip.extend_from_slice(&0u32.to_le_bytes());
        // PlaceObject2: HasClipActions|HasCharacter,
        // depth 1, character 5, then the clip actions.
        // ONE flag byte — the format's real header (the
        // second flag byte is PlaceObject3-only; this
        // fixture originally wrote two, mirroring the
        // walk's own misreading, §222).
        let mut place: Vec<u8> = Vec::new();
        place.push(0x82);
        place.extend_from_slice(&1u16.to_le_bytes());
        place.extend_from_slice(&5u16.to_le_bytes());
        place.extend_from_slice(&clip);
        // Sprite (39): id 9, 1 frame, the place tag, end.
        let mut sprite: Vec<u8> = Vec::new();
        sprite.extend_from_slice(&9u16.to_le_bytes());
        sprite.extend_from_slice(&1u16.to_le_bytes());
        sprite.extend_from_slice(&((26u16 << 6) | place.len() as u16).to_le_bytes());
        sprite.extend_from_slice(&place);
        sprite.extend_from_slice(&0u16.to_le_bytes());
        // Movie: header + sprite + end.
        let mut body: Vec<u8> = Vec::new();
        body.extend_from_slice(&[0x08, 0x00, 0x00, 0x18, 0x01, 0x00]);
        body.extend_from_slice(&((39u16 << 6) | sprite.len() as u16).to_le_bytes());
        body.extend_from_slice(&sprite);
        body.extend_from_slice(&0u16.to_le_bytes());
        let mut swf = Vec::new();
        swf.extend_from_slice(b"FWS");
        swf.push(15);
        swf.extend_from_slice(&((8 + body.len()) as u32).to_le_bytes());
        swf.extend_from_slice(&body);
        let (out, stats) = rewrite_swf_strings(&swf, &table).unwrap();
        assert_eq!(stats.pool_strings_changed, 1);
        assert!(!out.windows(11).any(|w| w == b"$ChangeUser"));
        assert!(out.windows(14).any(|w| w == b"Change Profile"));
    }
}
