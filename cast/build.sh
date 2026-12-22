#!/usr/bin/env bash
# Compila y firma TV Cast sin Gradle. Uso: [FAST=1] cast/build.sh [IP]  (con IP, tambien instala)
# FAST=1 no reduce las bibliotecas: tarda segundos en vez de un minuto, pero el APK pesa mas.
set -euo pipefail
cd "$(dirname "$0")"
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}; BT=$SDK/build-tools/34.0.0; JAR=$SDK/platforms/android-34/android.jar
NDK=$SDK/ndk/27.2.12479018
[[ -s deps/openssl/libcrypto.a && -s deps/hosts.txt && -s deps/r8.jar ]] || ./deps.sh
rm -rf build/apk build/classes build/gen build/aar build/assets; mkdir -p build/{classes,gen,aar,assets} build/apk/lib/armeabi-v7a
# Lo nativo se compila a la vez que lo de Java; solo se rehace lo que cambia.
native() {
  set -e
  cmake -S native -B build/native -Wno-dev -Wno-deprecated -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" -DANDROID_ABI=armeabi-v7a \
    -DANDROID_PLATFORM=android-28 -DANDROID_STL=c++_static -DCMAKE_BUILD_TYPE=Release -DDEPS="$PWD/deps" -DOPENSSL="$PWD/deps/openssl"
  cmake --build build/native -j2
  "$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip" -o build/apk/lib/armeabi-v7a/libcast.so build/native/libcast.so
}
native > build/native.log 2>&1 & native_job=$!
# Lista de bloqueo: dominios -> FNV-1a de 64 bits ordenados con signo (asi los busca Java).
python3 -I - <<'PY'
import struct
def h(s):
    v=0xcbf29ce484222325
    for c in s.encode(): v=(v^c)*0x100000001b3 & (2**64-1)
    return v-2**64 if v>>63 else v
d={l.split()[1].lower() for l in open("deps/hosts.txt") if l.startswith("0.0.0.0 ")}-{"0.0.0.0"}
v=sorted({h(x) for x in d})
open("build/assets/block.bin","wb").write(struct.pack(f">i{len(v)}q",len(v),*v))
print(len(v),"dominios bloqueados")
PY
cp assets/* build/assets/
"$BT/aapt2" compile --dir res -o build/res.zip
"$BT/aapt2" link -I "$JAR" -A build/assets --manifest AndroidManifest.xml --java build/gen --proguard build/aapt.pro -o build/base.apk build/res.zip
for a in deps/aar/*.aar; do n=$(basename "$a" .aar); unzip -qo -p "$a" classes.jar > "build/aar/$n.jar"; unzip -qo -p "$a" proguard.txt > "build/aar/$n.pro" 2>/dev/null || true; done
CP=$(printf '%s:' build/aar/*.jar deps/jar/*.jar)
find java build/gen -name '*.java' > build/src.txt
javac -nowarn -Xlint:none -source 8 -target 8 -bootclasspath "$JAR:$BT/core-lambda-stubs.jar" -cp "$CP" -d build/classes @build/src.txt 2>&1 \
  | grep -vE '^warning|warnings?$|^Note:|unknown enum constant|reason: class file|bootstrap' || true
[[ -f build/classes/dev/emi/cast/CastService.class ]] || { echo "ERROR: fallo javac"; exit 1; }
(cd build/classes && python3 -m zipfile -c ../app.jar dev)
printf '%s\n' '-keep class dev.emi.cast.Air { *; }' '-dontwarn **' '-dontobfuscate' > build/app.pro
if [[ -n ${FAST:-} ]]; then
  [[ -s build/libs/classes.dex ]] || { mkdir -p build/libs; java -cp deps/r8.jar com.android.tools.r8.D8 --release --min-api 28 --lib "$JAR" --output build/libs build/aar/*.jar deps/jar/*.jar 2>&1 | grep -iE -A3 '^error' || true; }
  mkdir -p build/appdex; java -cp deps/r8.jar com.android.tools.r8.D8 --release --min-api 28 --lib "$JAR" $(printf -- '--classpath %s ' build/aar/*.jar deps/jar/*.jar) --output build/appdex build/app.jar
  cp build/appdex/classes.dex build/apk/; [[ -s build/libs/classes.dex ]] || { echo 'ERROR: fallo D8'; exit 1; }; n=2; for d in build/libs/classes*.dex; do cp "$d" build/apk/classes$n.dex; n=$((n+1)); done
else
java -cp deps/r8.jar com.android.tools.r8.R8 --release --min-api 28 --lib "$JAR" --output build/apk \
  --pg-conf build/app.pro --pg-conf build/aapt.pro $(find build/aar -name '*.pro' -size +0 -printf '--pg-conf %p ') \
  build/app.jar build/aar/*.jar deps/jar/*.jar 2>&1 | grep -iE 'error|exception' || true
fi
[[ -s build/apk/classes.dex ]] || { echo "ERROR: fallo R8"; exit 1; }
wait $native_job || { grep -E 'error|undefined' build/native.log || true; echo "ERROR: fallo la parte nativa (build/native.log)"; exit 1; }
python3 -I - <<'PY'
import zipfile, pathlib
r = pathlib.Path("build/apk")
with zipfile.ZipFile("build/base.apk", "a", zipfile.ZIP_DEFLATED) as z:
    for f in sorted([*r.glob("classes*.dex"), *r.glob("lib/*/*.so")]): z.write(f, f.relative_to(r))
PY
"$BT/zipalign" -f 4 build/base.apk build/aligned.apk
KS=$HOME/.android/tvhome.keystore   # la misma firma que TV Home
"$BT/apksigner" sign --ks "$KS" --ks-pass pass:android --out build/tvcast.apk build/aligned.apk
ls -lh build/tvcast.apk
[[ -z ${1:-} ]] && exit 0
adb=$(command -v adb || echo "$SDK/platform-tools/adb")
"$adb" connect "$1:5555" >/dev/null
"$adb" -s "$1:5555" install -r build/tvcast.apk
"$adb" -s "$1:5555" shell am start -n dev.emi.cast/.MainActivity >/dev/null
