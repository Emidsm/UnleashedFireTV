#!/usr/bin/env bash
# Descarga (versiones fijas) y prepara las dependencias de TV Cast en cast/deps. Solo hace falta una vez.
set -euo pipefail
cd "$(dirname "$0")"; mkdir -p deps/aar deps/jar; cd deps
NDK=${ANDROID_HOME:-$HOME/Android/Sdk}/ndk/27.2.12479018
repo() { # carpeta url commit
  [[ -d $1/.git ]] && return
  git init -q "$1"; git -C "$1" fetch -q --depth 1 "$2" "$3"; git -C "$1" checkout -q FETCH_HEAD
}
repo UxPlay https://github.com/FDH2/UxPlay.git 026f9ba0a59d41002958e32f594c50d4be12c687 &
repo libplist https://github.com/libimobiledevice/libplist.git 9d06539e08414d12e83fd26b9a7d0d9216fb6643 &
repo alac https://github.com/macosforge/alac.git c38887c5c5e64a4b31108733bd79ca9b2496d987 &
wait
M=https://dl.google.com/android/maven2/androidx; C=https://repo1.maven.org/maven2
get() { [[ -s $1 ]] || { curl -sfL -o "$1.tmp" "$2" && mv "$1.tmp" "$1"; }; }
for a in common container database datasource decoder exoplayer exoplayer-dash exoplayer-hls extractor; do
  get aar/media3-$a.aar $M/media3/media3-$a/1.11.2/media3-$a-1.11.2.aar; done
get jar/annotation.jar $M/annotation/annotation-jvm/1.6.0/annotation-jvm-1.6.0.jar
get jar/guava.jar $C/com/google/guava/guava/33.3.1-android/guava-33.3.1-android.jar
get jar/failureaccess.jar $C/com/google/guava/failureaccess/1.0.2/failureaccess-1.0.2.jar
get jar/zxing.jar $C/com/google/zxing/core/3.5.3/core-3.5.3.jar
get r8.jar https://dl.google.com/android/maven2/com/android/tools/r8/9.6.3/r8-9.6.3.jar   # el de build-tools 34 falla con Media3
get hosts.txt https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts   # licencia MIT
if [[ ! -s openssl/libcrypto.a ]]; then
  V=openssl-3.5.10
  curl -sfL -O https://github.com/openssl/openssl/releases/download/$V/$V.tar.gz
  echo "809c73022dfbda5dc7c6c6908cb838d59cbbace61c02f4e6b5cbf0b3c456ca03  $V.tar.gz" | sha256sum -c --quiet
  tar xf $V.tar.gz; rm -rf openssl; mv $V openssl; cd openssl
  export ANDROID_NDK_ROOT=$NDK PATH=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin:$PATH
  ./Configure android-arm -D__ANDROID_API__=28 no-shared no-tests no-apps no-docs no-engine no-legacy no-ssl no-cms no-ts \
    no-ocsp no-cmp no-ct no-comp no-ml-kem no-ml-dsa no-slh-dsa >/dev/null
  make -s -j"$(( $(nproc) > 1 ? $(nproc) - 1 : 1 ))" build_libs >/dev/null
fi
echo "dependencias listas"
