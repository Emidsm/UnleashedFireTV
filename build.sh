#!/usr/bin/env bash
# Compila y firma el APK sin Gradle. Uso: build.sh [IP]  (con IP, tambien instala)
set -euo pipefail
cd "$(dirname "$0")"
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}; BT=$SDK/build-tools/34.0.0; JAR=$SDK/platforms/android-34/android.jar
NDK=$SDK/ndk/27.2.12479018/toolchains/llvm/prebuilt/linux-x86_64/bin
T=armv7-linux-androideabi
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER=$NDK/armv7a-linux-androideabi25-clang
export CC_armv7_linux_androideabi=$NDK/armv7a-linux-androideabi25-clang AR_armv7_linux_androideabi=$NDK/llvm-ar
cargo build --release --target $T
rm -rf build; mkdir -p build/classes build/apk/lib/armeabi-v7a
javac -nowarn -source 8 -target 8 -bootclasspath "$JAR" -d build/classes java/dev/emi/tvhome/*.java 2>&1 | grep -v 'warning' || true
"$BT/d8" --release --min-api 25 --lib "$JAR" --output build/apk build/classes/dev/emi/tvhome/*.class
cp target/$T/release/libtvhome.so build/apk/lib/armeabi-v7a/
"$BT/aapt2" compile --dir res -o build/res.zip
# Fondos opcionales: wallpapers/*.jpg (1920x1080). Sin ellos se usa el degradado.
mkdir -p build/assets/wall
find wallpapers -maxdepth 1 -name '*.jpg' -exec cp -t build/assets/wall {} + 2>/dev/null || true
"$BT/aapt2" link -I "$JAR" -A build/assets --manifest AndroidManifest.xml -o build/base.apk build/res.zip
(cd build/apk && python3 -m zipfile -c ../code.zip classes.dex lib >/dev/null)
python3 -I - <<'PY'
import zipfile
with zipfile.ZipFile("build/base.apk", "a", zipfile.ZIP_DEFLATED) as out, zipfile.ZipFile("build/code.zip") as src:
    for n in src.namelist():
        if not n.endswith("/"): out.writestr(n, src.read(n))
PY
"$BT/zipalign" -f 4 build/base.apk build/aligned.apk
KS=$HOME/.android/tvhome.keystore
[[ -f $KS ]] || { mkdir -p ~/.android; keytool -genkeypair -keystore "$KS" -storepass android -keypass android -alias tvhome -keyalg RSA -keysize 2048 -validity 10000 -dname CN=tvhome 2>/dev/null; }
"$BT/apksigner" sign --ks "$KS" --ks-pass pass:android --out build/tvhome.apk build/aligned.apk
ls -lh build/tvhome.apk
[[ -n ${1:-} ]] && exec ./setup.sh "$1"
exit 0
