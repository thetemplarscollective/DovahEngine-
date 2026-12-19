#!/usr/bin/env bash
# Run from any directory with bash scripts/restore-render-deps.sh.
# Requires Git, curl, GNU patch and sha256sum. No game data is needed.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
dest="$root/vendor/ruffle"
pbr="$root/vendor/bevy_pbr/src"
ruffle=89a7049965f3090e706265670df309a5128233ac
bevy=a0577b5c6a7b208719dd761c5c6a7a539e472a97
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cat > "$tmp/ruffle.sha" <<'SUMS'
3056a4b09b499326fc4b209d34ff522fa2f6cc12d88504e5e662728ce1092f79  core/src/avm1/globals/movie_clip.rs
5c6c4634efb4bfa9b687ab039da2383b9f176a99a1c99c737fc6e6918c647343  core/src/avm1/globals/selection.rs
22c26dee93d810235a71774b97b4c27a8bc89d07225a9bc43aa12d64fdb32851  core/src/avm1/globals/stage.rs
c9b71cac99bffb6e36ba6b4cc1b4f7c5e84096679777270e9976bc69821379b4  core/src/avm1/globals/system_capabilities.rs
b676de3c2ecf27a5c0851a8473b752d0c3542b7cf423793841dbb75a23c1607d  core/src/display_object/movie_clip.rs
5fc3fe7e6fd4549f6691d691dd48a47c03dc0ab6fbf17f3bcb0e7db5e05ce88a  core/src/display_object/stage.rs
87a8d0712109eb7b86e402b678e687651e4f7e5590d72a8466b701d165f4dbec  core/src/library.rs
4d9999f62dab001f231094e971b9a2581f8a7aa91c42e031c6cc4b81d6da19b8  core/src/loader.rs
df7a218d84b831587b64201bd1f8f8c2fbaf3b95ce48d7cf2c47b21fca248eaf  core/src/player.rs
7169d53b641ef63abb98fc771ff1c944b53fbeab3ed040ed57d1f01339ffa32b  core/assets/notosans.subset.ttf.gz
SUMS
cat > "$tmp/pbr.sha" <<'SUMS'
8b7f0244828e3729868f2060e10f184663a3ca87b58e733cb7cf7aa86b168117  bluenoise/stbn.ktx2
3090e8136a63be266b635f4f3700c5b3daf93a1a9d288699577c1e0c7d194415  environment_map/dfg.ktx2
9387e608cb925af0fa56739d0cc0cb674bddc226e45fe7f2065df722587d06e8  ltc/ltc.ktx2
SUMS

verify_ruffle() (
    cd "$1"
    for manifest in Cargo.toml core/Cargo.toml render/Cargo.toml render/wgpu/Cargo.toml; do
        test -s "$manifest" || { echo "Missing $manifest in $PWD" >&2; exit 1; }
    done
    sha256sum -c "$tmp/ruffle.sha"
)

# Never reset or patch a developer's existing checkout.
if [[ -e "$dest/Cargo.toml" || -e "$dest/core" ]]; then
    verify_ruffle "$dest"
else
    src="$tmp/ruffle"
    git init -q "$src"
    git -C "$src" fetch --quiet --depth=1 https://github.com/ruffle-rs/ruffle.git "$ruffle"
    git -C "$src" checkout --quiet --detach "$ruffle"
    test "$(git -C "$src" rev-parse HEAD)" = "$ruffle"
    for patch_file in \
        0001-call-root-function.patch \
        0002-clip-state.patch \
        0003-stage-visible-rect.patch \
        0004-goto-float-frame.patch \
        0005-nested-imports.patch \
        0006-set-clip-variable.patch \
        0007-safe-area-insets.patch \
        0008-selection-controller-focus.patch \
        0009-clip-children-diagnostic.patch \
        0010-get-clip-variable.patch
    do
        strip=1
        if [[ $patch_file == 0001-* ]]; then strip=0; fi
        patch --batch --forward --fuzz=0 -d "$src" -p"$strip" < "$dest/$patch_file"
    done
    verify_ruffle "$src"
    # Include hidden upstream files but never install its Git metadata.
    shopt -s dotglob nullglob
    for file in "$src"/*; do
        name=$(basename "$file")
        [[ $name == .git ]] && continue
        if [[ -e "$dest/$name" || -L "$dest/$name" ]]; then
            echo "Refusing to overwrite $dest/$name" >&2
            exit 1
        fi
    done
    for file in "$src"/*; do
        [[ $(basename "$file") == .git ]] || cp -a "$file" "$dest/"
    done
    verify_ruffle "$dest"
fi

while read -r hash path; do
    if [[ ! -e "$pbr/$path" && ! -L "$pbr/$path" ]]; then
        curl -fsSL --retry 3 "https://raw.githubusercontent.com/bevyengine/bevy/$bevy/crates/bevy_pbr/src/$path" -o "$tmp/texture"
        echo "$hash  $tmp/texture" | sha256sum -c -
        mkdir -p "$(dirname "$pbr/$path")"
        cp -n "$tmp/texture" "$pbr/$path"
    fi
done < "$tmp/pbr.sha"
(cd "$pbr" && sha256sum -c "$tmp/pbr.sha")
