#!/usr/bin/env bash
# CI-only side-by-side test package. Ephemeral key never leaves runner.
set -euo pipefail
sdk="$ANDROID_HOME"
bt=$(find "$sdk/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)
jar=$(find "$sdk/platforms" -name android.jar | sort -V | tail -1)
bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
export CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_DEV_DEBUG=0
cargo +stable build --locked --lib -p dovah-app --target aarch64-linux-android -j 2
root=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/lib/arm64-v8a"
so="$work/lib/arm64-v8a/libdovah_app.so"
"$bin/llvm-strip" --strip-unneeded -o "$so" target/aarch64-linux-android/debug/libdovah_app.so
"$bin/llvm-readelf" -Ws "$so" > "$work/symbols"
grep ' ANativeActivity_onCreate$' "$work/symbols"
"$bin/llvm-readelf" -d "$so" | grep NEEDED
if "$bin/llvm-readelf" -d "$so" | grep -q 'libc++_shared.so'; then
    cp "$bin/../sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" "$work/lib/arm64-v8a/"
fi
cd "$work"
cat > AndroidManifest.xml <<'XML'
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="com.dovahengine.menu040" android:versionCode="40" android:versionName="0.4.40">
    <uses-sdk android:minSdkVersion="26" android:targetSdkVersion="34"/>
    <uses-permission android:name="android.permission.MANAGE_EXTERNAL_STORAGE"/>
    <uses-permission android:name="android.permission.READ_EXTERNAL_STORAGE" android:maxSdkVersion="32"/>
    <application android:hasCode="false" android:icon="@mipmap/ic_launcher"
        android:label="DovahEngine Menu Test" android:appCategory="game" android:isGame="true"
        android:extractNativeLibs="true" android:theme="@android:style/Theme.Black.NoTitleBar.Fullscreen">
        <activity android:name="android.app.NativeActivity" android:exported="true"
            android:screenOrientation="landscape" android:configChanges="orientation|keyboardHidden|screenSize|screenLayout|density">
            <meta-data android:name="android.app.lib_name" android:value="dovah_app"/>
            <intent-filter>
                <action android:name="android.intent.action.MAIN"/>
                <category android:name="android.intent.category.LAUNCHER"/>
            </intent-filter>
        </activity>
    </application>
</manifest>
XML
app="$root/crates/dovah-app"
test -s "$app/assets/ui/09_sprint.png"
"$bt/aapt2" compile --dir "$app/android_res" -o res.zip
"$bt/aapt2" link -I "$jar" --manifest AndroidManifest.xml -A "$app/assets" -o raw.apk res.zip
zip -q -r raw.apk lib
"$bt/zipalign" -f -P 16 4 raw.apk aligned.apk
keytool -genkeypair -alias menu -keystore test.p12 -storepass android -keypass android -keyalg RSA -keysize 2048 -validity 3650 -dname "CN=DovahEngine Menu Test"
out="$root/DovahEngine-Menu-0.4.40.apk"
"$bt/apksigner" sign --ks test.p12 --ks-pass pass:android --out "$out" aligned.apk
"$bt/apksigner" verify --verbose "$out"
"$bt/aapt" dump badging "$out"
sha256sum "$out"
