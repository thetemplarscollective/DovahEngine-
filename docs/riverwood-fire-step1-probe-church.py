#!/usr/bin/env python3
"""Church — independent ground-truth probe for the fire particle parser.

Reads the three Riverwood fire NIFs (+ the forge cross-check file)
straight out of the Meshes BSAs with my own BSA reader, walks the
NIF block table with my own header parse, and decodes the particle
fields from raw byte offsets derived from the format structure.
Nothing here imports or reads Ultron's Rust code or his Python
probes. The EXPECT dict at the bottom holds the claims under test
(the register appendix + the landed test assertions); the probe's
job is to confirm or refute them from the bytes.
"""
import struct, sys
import lz4.block

TD = "/home/hatch/workspace/dovahengine/test-data"

# ---------------------------------------------------------------- BSA
def file_bytes(data, fsize, foff, compressed_default):
    compressed = compressed_default
    if fsize & 0x40000000:
        compressed = not compressed
        fsize &= ~0x40000000
    blob = data[foff:foff + fsize]
    if compressed:
        (usize,) = struct.unpack_from("<I", blob, 0)
        payload = blob[4:]
        try:
            if payload[:4] == b"\x04\x22\x4d\x18":  # LZ4 frame magic
                import lz4.frame
                return lz4.frame.decompress(payload)
            return lz4.block.decompress(payload, uncompressed_size=usize)
        except Exception:
            return None
    return blob

def extract_nif(folder, name):
    """Proper BSA lookup by folder+filename using the name block."""
    for bsa in ["Skyrim_-_Meshes0.bsa", "Skyrim_-_Meshes1.bsa"]:
        data = open(f"{TD}/{bsa}", "rb").read()
        (version, folder_off, arch_flags, n_folders, n_files,
         tot_folder_len, tot_file_len, file_flags) = struct.unpack_from("<8I", data, 4)
        folders = []
        pos = 36
        for _ in range(n_folders):
            h, cnt, _unk, off = struct.unpack_from("<QIIQ", data, pos)
            folders.append((cnt, off)); pos += 24
        compressed_default = bool(arch_flags & 0x4)
        # Walk folders, collecting (folder, [(size, offset)...]) and
        # remember where the name block begins: right after the last
        # folder's file records region — it is at the end of the
        # folder-data area; compute by tracking max record end.
        entries = []  # (folder, size, offset) in archive order
        for cnt, off in folders:
            # Empirically (verified on records 1 and 892 of
            # Meshes0): the stored folder offset resolves with
            # the header's 7th field (total file-name length)
            # as subtrahend, not the 6th.
            p = off - tot_file_len
            nlen = data[p]; p += 1
            fname = data[p:p + nlen - 1].decode("utf-8", "replace").lower(); p += nlen
            for _ in range(cnt):
                fh, fsize, foff = struct.unpack_from("<QII", data, p); p += 16
                entries.append((fname, fsize, foff))
        # Name block: follows the folder-data area, whose size is
        # header-determined: folder names (tot_folder_len bytes
        # incl. NULs) + one length byte per folder + 16 bytes per
        # file record, after the 36-byte header + 24-byte records.
        p = 36 + 24 * n_folders + tot_folder_len + n_folders + 16 * n_files
        name_block = data[p:p + tot_file_len]
        names = name_block.split(b"\x00")
        assert len(names) >= len(entries), (len(names), len(entries))
        want = folder.replace("/", "\\").lower()
        for (fname, fsize, foff), nm in zip(entries, names):
            nm = nm.decode("utf-8", "replace").lower()
            if fname == want and nm == name:
                return file_bytes(data, fsize, foff, compressed_default)
    raise KeyError(f"{folder}\\{name}")

# ---------------------------------------------------------------- NIF
class Nif:
    def __init__(self, raw):
        self.raw = raw
        nl = raw.index(b"\n")
        pos = nl + 1
        u32 = lambda p: struct.unpack_from("<I", raw, p)[0]
        u16 = lambda p: struct.unpack_from("<H", raw, p)[0]
        self.version = u32(pos); pos += 4
        pos += 1  # endian
        pos += 4  # user version
        self.num_blocks = u32(pos); pos += 4
        self.bs_version = u32(pos); pos += 4
        def expstr(p):
            ln = raw[p]
            return p + 1 + ln
        pos = expstr(pos)                      # author
        if self.bs_version < 131:
            pos = expstr(pos)                  # process script
        pos = expstr(pos)                      # export script
        if self.bs_version >= 103:
            pos = expstr(pos)                  # max filepath
        n_types = u16(pos); pos += 2
        self.types = []
        for _ in range(n_types):
            ln = u32(pos); pos += 4
            self.types.append(raw[pos:pos + ln].decode()); pos += ln
        self.type_idx = [u16(pos + 2 * i) for i in range(self.num_blocks)]
        pos += 2 * self.num_blocks
        self.sizes = [u32(pos + 4 * i) for i in range(self.num_blocks)]
        pos += 4 * self.num_blocks
        n_strings = u32(pos); pos += 4
        pos += 4  # max string length
        self.strings = []
        for _ in range(n_strings):
            ln = u32(pos); pos += 4
            self.strings.append(raw[pos:pos + ln].decode("utf-8", "replace")); pos += ln
        n_groups = u32(pos); pos += 4 + 4 * n_groups
        self.offsets = []
        for s in self.sizes:
            self.offsets.append(pos); pos += s
        assert pos <= len(raw)

    def block(self, i):
        return self.raw[self.offsets[i]:self.offsets[i] + self.sizes[i]]
    def btype(self, i):
        return self.types[self.type_idx[i]]
    def string(self, idx):
        return self.strings[idx] if 0 <= idx < len(self.strings) else f"<bad {idx}>"

def i32(b, o): return struct.unpack_from("<i", b, o)[0]
def u32(b, o): return struct.unpack_from("<I", b, o)[0]
def u16(b, o): return struct.unpack_from("<H", b, o)[0]
def f32(b, o): return struct.unpack_from("<f", b, o)[0]
def f32s(b, o, n): return list(struct.unpack_from(f"<{n}f", b, o))

def av_object(b):
    """NiObjectNET + NiAVObject head. Returns (name_idx, controller_ref, end).
    Byte-verified on the fireplace system block: name, extra list,
    controller, flags u32, translation, rotation, scale, collision
    ref -> 72 bytes with an empty extra list; the vertex-desc
    constant anchors the tail from there."""
    name = i32(b, 0)
    n_extra = u32(b, 4)
    o = 8 + 4 * n_extra
    controller = i32(b, o); o += 4
    o += 4            # flags (u32 at BS > 26)
    o += 12 + 36 + 4  # translation, rotation, scale
    o += 4            # collision object ref
    return name, controller, o

def ctlr_base(b):
    return dict(next=i32(b, 0), flags=u16(b, 4), freq=f32(b, 6),
                phase=f32(b, 10), start=f32(b, 14), stop=f32(b, 18),
                target=i32(b, 22))

def mod_head(nif, b):
    return dict(name=nif.string(i32(b, 0)), order=i32(b, 4),
                target=i32(b, 8), active=b[12])

# ---------------------------------------------------------------- systems
def decode_system(nif, idx):
    b = nif.block(idx)
    name_idx, controller, o = av_object(b)
    out = dict(name=nif.string(name_idx), block=idx)
    o += 16  # bounding sphere
    out["skin"] = i32(b, o); o += 4
    out["shader"] = i32(b, o); o += 4
    out["alpha"] = i32(b, o); o += 4
    out["desc"] = struct.unpack_from("<Q", b, o)[0]; o += 8
    out["desc2"] = struct.unpack_from("<Q", b, o)[0]; o += 8
    out["data_ref"] = i32(b, o); o += 4
    out["world"] = b[o]; o += 1
    n_mod = u32(b, o); o += 4
    out["modifiers"] = [i32(b, o + 4 * i) for i in range(n_mod)]
    o += 4 * n_mod
    out["sys_bytes_consumed"] = o
    out["sys_block_size"] = len(b)

    # pool data
    db = nif.block(out["data_ref"])
    out["cap"] = i32(db, 4)
    out["baked"] = db[47]
    out["data_block_size"] = len(db)
    out["data_invariant_ok"] = (len(db) == 70 + 16 * out["baked"])

    # controller chain
    out["chain"] = []
    birth = None; phase = None; stop = None; mid_name = None; active_keys = None
    mod_active = []
    ref = controller
    guard = 0
    while ref >= 0 and guard < 64:
        guard += 1
        t = nif.btype(ref); cb = nif.block(ref)
        base = ctlr_base(cb)
        entry = dict(ref=ref, type=t, phase=base["phase"], stop=base["stop"])
        if t == "NiPSysEmitterCtlr":
            birth_ref = i32(cb, 26); name_idx2 = i32(cb, 30); vis_ref = i32(cb, 34)
            mid_name = nif.string(name_idx2)
            entry["mid_string_idx"] = name_idx2
            ib = nif.block(birth_ref)
            entry["birth_interp_type"] = nif.btype(birth_ref)
            if nif.btype(birth_ref) == "NiFloatInterpolator":
                birth = f32(ib, 0); entry["birth_data_ref"] = i32(ib, 4)
            phase, stop = base["phase"], base["stop"]
            # visibility chain
            vb = nif.block(vis_ref)
            if nif.btype(vis_ref) in ("NiBoolInterpolator", "NiBoolTimelineInterpolator"):
                dref = i32(vb, 1)
                dblk = nif.block(dref)
                cnt = u32(dblk, 0)
                active_keys = [(f32(dblk, 8 + 5 * k), dblk[12 + 5 * k]) for k in range(cnt)]
        elif t == "NiPSysModifierActiveCtlr":
            iref = i32(cb, 26); nm = nif.string(i32(cb, 30))
            vb = nif.block(iref)
            keys = None
            if nif.btype(iref) in ("NiBoolInterpolator", "NiBoolTimelineInterpolator"):
                dref = i32(vb, 1)
                dblk = nif.block(dref)
                cnt = u32(dblk, 0)
                keys = [(f32(dblk, 8 + 5 * k), dblk[12 + 5 * k]) for k in range(cnt)]
            mod_active.append((nm, keys))
        out["chain"].append(entry)
        ref = base["next"]
    out["birth"] = birth; out["phase"] = phase; out["stop"] = stop
    out["emitter_ctlr_name"] = mid_name
    out["emitter_active_keys"] = active_keys
    out["modifier_active"] = mod_active

    # modifiers
    mods = {}
    for mref in out["modifiers"]:
        t = nif.btype(mref); mb = nif.block(mref)
        head = mod_head(nif, mb)
        if t == "NiPSysCylinderEmitter":
            fl = f32s(mb, 13, 14)
            mods["emitter"] = dict(head=head, floats=fl,
                                   speed=fl[0], speed_var=fl[1], decl=fl[2],
                                   decl_var=fl[3], planar=fl[4], planar_var=fl[5],
                                   color=fl[6:10], size=fl[10], radius_var=fl[11],
                                   life=fl[12], life_var=fl[13],
                                   obj=i32(mb, 69), radius=f32(mb, 73),
                                   height=f32(mb, 77), size_bytes=len(mb))
        elif t == "NiPSysAgeDeathModifier":
            mods["agedeath"] = dict(head=head, spawn_on_death=mb[13],
                                    spawn_ref=i32(mb, 14),
                                    spawn_ref_type=nif.btype(i32(mb, 14)),
                                    size_bytes=len(mb))
        elif t == "NiPSysSpawnModifier":
            mods["spawn"] = dict(head=head, generations=u16(mb, 13),
                                 pct=f32(mb, 15), min=u16(mb, 19), max=u16(mb, 21),
                                 speed_var=f32(mb, 23), dir_var=f32(mb, 27),
                                 life=f32(mb, 31), life_var=f32(mb, 35),
                                 size_bytes=len(mb))
        elif t == "BSPSysScaleModifier":
            cnt = u32(mb, 13)
            keys = f32s(mb, 17, cnt)
            mods["scale"] = dict(head=head, count=cnt, first=keys[0],
                                 last=keys[-1], size_bytes=len(mb),
                                 size_ok=(len(mb) == 17 + 4 * cnt))
        elif t == "NiPSysGravityModifier":
            mods.setdefault("gravity", []).append(dict(
                head=head, obj=i32(mb, 13), axis=f32s(mb, 17, 3),
                decay=f32(mb, 29), strength=f32(mb, 33),
                force_type=i32(mb, 37), turb=f32(mb, 41),
                turb_scale=f32(mb, 45), world_aligned=mb[49],
                size_bytes=len(mb)))
        elif t == "BSPSysSimpleColorModifier":
            fl = f32s(mb, 13, 18)
            mods["color"] = dict(head=head, percents=fl[:6],
                                 stops=[fl[6:10], fl[10:14], fl[14:18]],
                                 size_bytes=len(mb))
        elif t == "NiPSysRotationModifier":
            mods["rotation"] = dict(head=head, speed=f32(mb, 13),
                                    speed_var=f32(mb, 17), angle=f32(mb, 21),
                                    angle_var=f32(mb, 25),
                                    axis=f32s(mb, 31, 3), size_bytes=len(mb))
        elif t == "BSPSysLODModifier":
            mods["lod"] = dict(head=head, floats=f32s(mb, 13, 4), size_bytes=len(mb))
        elif t == "NiPSysDragModifier":
            mods.setdefault("drag", []).append(dict(
                head=head, obj=i32(mb, 13), axis=f32s(mb, 17, 3),
                pct=f32(mb, 29), range=f32(mb, 33), falloff=f32(mb, 37),
                size_bytes=len(mb)))
        elif t == "BSPSysSubTexModifier":
            mods["subtex"] = dict(head=head, floats=f32s(mb, 13, 7), size_bytes=len(mb))
        else:
            mods.setdefault("other", []).append((t, head, len(mb)))
    out["mods"] = mods
    return out

def load_systems(folder, name):
    raw = extract_nif(folder, name)
    nif = Nif(raw)
    systems = []
    for i in range(nif.num_blocks):
        if nif.btype(i) == "NiParticleSystem":
            systems.append(decode_system(nif, i))
    return nif, systems

# ---------------------------------------------------------------- report
FAILS = []
def chk(label, actual, expected, tol=1e-4):
    ok = actual is not None and abs(actual - expected) <= tol
    print(f"  [{'OK ' if ok else 'FAIL'}] {label}: probe={actual} expected={expected}")
    if not ok:
        FAILS.append(label)

def show(sysd):
    m = sysd["mods"]
    print(f"SYSTEM {sysd['name']} (block {sysd['block']}): "
          f"cap={sysd['cap']} baked={sysd['baked']} data_size={sysd['data_block_size']} "
          f"invariant_ok={sysd['data_invariant_ok']} birth={sysd['birth']} "
          f"phase={sysd['phase']} stop={sysd['stop']} world={sysd['world']}")
    print(f"  system block: size={sysd['sys_block_size']} consumed={sysd['sys_bytes_consumed']} "
          f"desc={sysd['desc']:#x} desc2={sysd['desc2']:#x} ctlr_name={sysd['emitter_ctlr_name']!r} "
          f"active_keys={sysd['emitter_active_keys']}")
    if "emitter" in m:
        e = m["emitter"]
        print(f"  emitter '{e['head']['name']}': speed={e['speed']}±{e['speed_var']} "
              f"decl_var={e['decl_var']} planar_var={e['planar_var']} size={e['size']} "
              f"radius_var={e['radius_var']} life={e['life']}±{e['life_var']} "
              f"cyl r={e['radius']} h={e['height']} bytes={e['size_bytes']}")
    if "agedeath" in m:
        a = m["agedeath"]
        print(f"  agedeath: spawn_on_death={a['spawn_on_death']} spawn_ref={a['spawn_ref']} "
              f"-> {a['spawn_ref_type']} bytes={a['size_bytes']}")
    if "spawn" in m:
        s = m["spawn"]
        print(f"  spawn: gen={s['generations']} pct={s['pct']} min={s['min']} max={s['max']} "
              f"life={s['life']}±{s['life_var']} bytes={s['size_bytes']}")
    if "gravity" in m:
        print(f"  gravity: {[(g['strength'], g['axis'], g['turb_scale']) for g in m['gravity']]}")
    if "scale" in m:
        s = m["scale"]
        print(f"  scale: count={s['count']} first={s['first']} last={s['last']} size_ok={s['size_ok']}")
    if "color" in m:
        c = m["color"]
        print(f"  simplecolor: percents={[round(x,4) for x in c['percents']]} stops={c['stops']}")
    if "rotation" in m:
        r = m["rotation"]
        print(f"  rotation: speed={r['speed']}±{r['speed_var']} angle={r['angle']} axis={r['axis']}")
    if "lod" in m:
        print(f"  lod: {m['lod']['floats']}")
    if "drag" in m:
        print(f"  drag: {[(d['pct'], d['axis']) for d in m['drag']]}")
    if "subtex" in m:
        print(f"  subtex: {m['subtex']['floats']}")
    if sysd["modifier_active"]:
        print(f"  modifier_active: {[(n, k) for n, k in sysd['modifier_active']]}")
    if "emitter" in m and sysd["birth"] is not None:
        print(f"  pool identity: birth x life = {sysd['birth'] * m['emitter']['life']:.2f} vs cap {sysd['cap']}")

if __name__ == "__main__":
    fp_nif, fp = load_systems("meshes/clutter/woodfires", "fireplacewood01burning.nif")
    print(f"== FIREPLACE ({fp_nif.num_blocks} blocks, {len(fp)} systems) ==")
    for s in fp: show(s)
    fl = next(s for s in fp if s["name"] == "FlamesSmall01")
    sm = next(s for s in fp if s["name"] == "smoke")
    print("-- fireplace checks vs register/test claims --")
    chk("flames cap", fl["cap"], 7); chk("flames baked", fl["baked"], 8)
    chk("flames birth", fl["birth"], 15.0); chk("flames phase", fl["phase"], 35.03, 0.01)
    chk("flames stop", fl["stop"], 3.3333, 0.001)
    chk("flames sys size", fl["sys_block_size"], 165)
    chk("flames speed", fl["mods"]["emitter"]["speed"], 45.0)
    chk("flames speed_var", fl["mods"]["emitter"]["speed_var"], 40.5)
    chk("flames size", fl["mods"]["emitter"]["size"], 16.0)
    chk("flames radius_var", fl["mods"]["emitter"]["radius_var"], 1.92, 0.001)
    chk("flames life", fl["mods"]["emitter"]["life"], 0.4)
    chk("flames life_var", fl["mods"]["emitter"]["life_var"], 0.1333, 0.001)
    chk("flames cyl radius", fl["mods"]["emitter"]["radius"], 20.0)
    chk("flames cyl height", fl["mods"]["emitter"]["height"], 0.07, 0.001)
    chk("flames gravity", fl["mods"]["gravity"][0]["strength"], 112.5)
    chk("flames scale count", fl["mods"]["scale"]["count"], 24)
    chk("flames scale first", fl["mods"]["scale"]["first"], 1.0)
    chk("flames scale last", fl["mods"]["scale"]["last"], 0.5)
    a = fl["mods"]["agedeath"]
    print(f"  agedeath ref resolves to SpawnModifier: {a['spawn_ref_type'] == 'NiPSysSpawnModifier'} (ref {a['spawn_ref']})")
    chk("spawn life = emitter life", fl["mods"]["spawn"]["life"], 0.4)
    chk("spawn pct", fl["mods"]["spawn"]["pct"], 1.0)
    c = fl["mods"]["color"]
    chk("flames fade_in", c["percents"][0], 0.1); chk("flames fade_out", c["percents"][1], 0.15)
    chk("flames grey stop", c["stops"][1][0], 0.6039, 0.001)
    chk("flames stop alphas 0/1/0", (c["stops"][0][3], c["stops"][1][3], c["stops"][2][3]), (0, 1, 0)) if False else \
        print(f"  stop alphas: {[s[3] for s in c['stops']]}")
    chk("flames rot speed", fl["mods"]["rotation"]["speed"], 0.2618, 0.001)
    chk("flames rot angle", fl["mods"]["rotation"]["angle"], 0.0)
    print(f"  emitter ctlr name == emitter head name: "
          f"{fl['emitter_ctlr_name'] == fl['mods']['emitter']['head']['name']} "
          f"({fl['emitter_ctlr_name']!r} vs {fl['mods']['emitter']['head']['name']!r})")
    chk("smoke cap", sm["cap"], 100); chk("smoke baked", sm["baked"], 16)
    chk("smoke birth", sm["birth"], 15.0); chk("smoke phase", sm["phase"], 89.59, 0.01)
    chk("smoke speed", sm["mods"]["emitter"]["speed"], 60.0)
    chk("smoke life", sm["mods"]["emitter"]["life"], 2.0)
    chk("smoke life_var", sm["mods"]["emitter"]["life_var"], 0.4)
    chk("smoke cyl radius", sm["mods"]["emitter"]["radius"], 16.2, 0.01)
    chk("smoke cyl height", sm["mods"]["emitter"]["height"], 8.96, 0.01)
    chk("smoke gravity", sm["mods"]["gravity"][0]["strength"], 7.2, 0.01)
    chk("smoke scale count", sm["mods"]["scale"]["count"], 120)
    chk("smoke scale last", sm["mods"]["scale"]["last"], 2.0)

    cf_nif, cf = load_systems("meshes/clutter/woodfires", "campfire01landburning.nif")
    print(f"\n== CAMPFIRE ({cf_nif.num_blocks} blocks, {len(cf)} systems) ==")
    for s in cf: show(s)
    cfl = next(s for s in cf if s["name"] == "FlamesSmall02")
    emb = next(s for s in cf if s["name"] == "Firearticles01")
    csm = next(s for s in cf if s["name"] == "smoke01")
    print("-- campfire checks --")
    chk("camp flames cap", cfl["cap"], 9); chk("camp flames baked", cfl["baked"], 8)
    chk("camp flames birth", cfl["birth"], 15.0)
    chk("camp flames life", cfl["mods"]["emitter"]["life"], 0.4667, 0.001)
    chk("embers cap", emb["cap"], 17); chk("embers baked", emb["baked"], 64)
    chk("embers birth", emb["birth"], 7.5); chk("embers phase", emb["phase"], 58.50, 0.01)
    chk("embers life", emb["mods"]["emitter"]["life"], 1.0)
    chk("embers size", emb["mods"]["emitter"]["size"], 20.0)
    chk("embers cyl radius", emb["mods"]["emitter"]["radius"], 32.1, 0.01)
    chk("embers cyl height", emb["mods"]["emitter"]["height"], 2.06, 0.01)
    chk("camp smoke cap", csm["cap"], 102); chk("camp smoke baked", csm["baked"], 16)
    chk("camp smoke birth", csm["birth"], 15.0)

    fx_nif, fx = load_systems("meshes/effects/ambient", "fxsmokeriverwoodsmith01.nif")
    print(f"\n== FXSMOKE ({fx_nif.num_blocks} blocks, {len(fx)} systems) ==")
    for s in fx: show(s)
    f = fx[0]
    print("-- fxsmoke checks --")
    chk("fx cap", f["cap"], 130); chk("fx baked", f["baked"], 16)
    chk("fx birth", f["birth"], 8.4, 0.001); chk("fx phase", f["phase"], 80.87, 0.01)
    chk("fx speed", f["mods"]["emitter"]["speed"], 60.0)
    chk("fx speed_var", f["mods"]["emitter"]["speed_var"], 42.0)
    chk("fx decl_var", f["mods"]["emitter"]["decl_var"], 0.0942, 0.001)
    chk("fx planar_var", f["mods"]["emitter"]["planar_var"], 0.1885, 0.001)
    chk("fx size", f["mods"]["emitter"]["size"], 75.0)
    chk("fx life", f["mods"]["emitter"]["life"], 15.0)
    chk("fx cyl radius", f["mods"]["emitter"]["radius"], 70.0)
    chk("fx cyl height", f["mods"]["emitter"]["height"], 6.08, 0.01)
    gs = [g["strength"] for g in f["mods"]["gravity"]]
    print(f"  gravity stack: {gs} (expect [180, 72, 162])")
    chk("fx scale count", f["mods"]["scale"]["count"], 900)
    chk("fx scale first", f["mods"]["scale"]["first"], 0.3, 0.001)
    chk("fx scale last", f["mods"]["scale"]["last"], 4.0)
    print(f"  desc2 raw: {f['desc2']:#x} (expect 0x004000c800000000)")
    print(f"  modifier_active tracks: {len(f['modifier_active'])} (expect 3)")

    fg_nif, fg = load_systems("meshes/clutter/blacksmith/blacksmithforge01", "blacksmithforge01.nif")
    print(f"\n== FORGE cross-check ({fg_nif.num_blocks} blocks, {len(fg)} systems) ==")
    for s in fg:
        show(s)
        print(f"  birth interp types in chain: {[e.get('birth_interp_type') for e in s['chain']]}")

    print(f"\n==== FAILURES: {len(FAILS)} {FAILS if FAILS else ''}")
