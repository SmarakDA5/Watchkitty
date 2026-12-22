#!/usr/bin/env bash
set -euo pipefail

PROFILE="${1:-release}"
MIN_API="${MIN_API:-21}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SDK_DIR="${ANDROID_HOME:-$HOME/Android/Sdk}"
NDK_DIR="${ANDROID_NDK_HOME:-$(find "$SDK_DIR/ndk" -maxdepth 1 -mindepth 1 -type d | sort -V | tail -n 1)}"

HOST_OS="$(uname -s)"
case "$HOST_OS" in
  Linux*)  HOST_TAG="linux-x86_64" ;;
  Darwin*) HOST_TAG="darwin-x86_64" ;;
  *) echo "Unsupported host OS: $HOST_OS"; exit 1 ;;
esac

TOOLCHAIN="$NDK_DIR/toolchains/llvm/prebuilt/$HOST_TAG/bin"
export PATH="$TOOLCHAIN:$PATH"
export ANDROID_NDK_HOME="$NDK_DIR"
export ANDROID_HOME="$SDK_DIR"

rustup target add armv7-linux-androideabi aarch64-linux-android x86_64-linux-android

build_abi() {
  local ABI="$1" TRIPLE="$2" CLANG="$3" ENV_KEY="$4" CC_KEY="$5" EXTRA_FLAGS="$6"
  echo "=== Building watchkitty-jni for $ABI ($TRIPLE, API $MIN_API) ==="
  export "CARGO_TARGET_${ENV_KEY}_LINKER=$TOOLCHAIN/$CLANG"
  export "CARGO_TARGET_${ENV_KEY}_AR=$TOOLCHAIN/llvm-ar"
  export "CC_${CC_KEY}=$TOOLCHAIN/$CLANG"
  export "AR_${CC_KEY}=$TOOLCHAIN/llvm-ar"
  local CLANG_TARGET="${CLANG%-clang}"
  local SYSROOT="$NDK_DIR/toolchains/llvm/prebuilt/$HOST_TAG/sysroot"
  export "BINDGEN_EXTRA_CLANG_ARGS_${CC_KEY}=--sysroot=$SYSROOT --target=$CLANG_TARGET"
  if [[ -n "$EXTRA_FLAGS" ]]; then
    export "CARGO_TARGET_${ENV_KEY}_RUSTFLAGS=$EXTRA_FLAGS"
  fi
  if [[ "$PROFILE" == "release" ]]; then
    cargo build -p watchkitty-jni --target "$TRIPLE" --release
    SO_SRC="$REPO_ROOT/target/$TRIPLE/release/libwatchkitty_core.so"
  else
    cargo build -p watchkitty-jni --target "$TRIPLE"
    SO_SRC="$REPO_ROOT/target/$TRIPLE/debug/libwatchkitty_core.so"
  fi
  mkdir -p "$REPO_ROOT/android/app/src/main/jniLibs/$ABI"
  cp "$SO_SRC" "$REPO_ROOT/android/app/src/main/jniLibs/$ABI/libwatchkitty_core.so"
}

cd "$REPO_ROOT"
build_abi "armeabi-v7a" "armv7-linux-androideabi" "armv7a-linux-androideabi${MIN_API}-clang" "ARMV7_LINUX_ANDROIDEABI" "armv7_linux_androideabi" ""
build_abi "arm64-v8a"   "aarch64-linux-android"   "aarch64-linux-android${MIN_API}-clang"   "AARCH64_LINUX_ANDROID"   "aarch64_linux_android"   "-C link-arg=-Wl,-z,max-page-size=16384"
build_abi "x86_64"      "x86_64-linux-android"    "x86_64-linux-android${MIN_API}-clang"    "X86_64_LINUX_ANDROID"    "x86_64_linux_android"    "-C link-arg=-Wl,-z,max-page-size=16384"

echo "sdk.dir=$SDK_DIR" > "$REPO_ROOT/android/local.properties"
if command -v gradle >/dev/null 2>&1; then
  cd "$REPO_ROOT/android"
  if [[ "$PROFILE" == "release" ]]; then
    gradle assemblePhoneRelease assembleTvRelease --no-daemon
    mkdir -p "$REPO_ROOT/release-dist"
    APK_BASE="$REPO_ROOT/android/app/build/outputs/apk"
    [[ -f "$APK_BASE/phone/release/app-phone-universal-release.apk" ]]   && cp "$APK_BASE/phone/release/app-phone-universal-release.apk"   "$REPO_ROOT/release-dist/watchkitty-android-universal.apk"
    [[ -f "$APK_BASE/phone/release/app-phone-arm64-v8a-release.apk" ]]   && cp "$APK_BASE/phone/release/app-phone-arm64-v8a-release.apk"   "$REPO_ROOT/release-dist/watchkitty-android-arm64-v8a.apk"
    [[ -f "$APK_BASE/phone/release/app-phone-armeabi-v7a-release.apk" ]] && cp "$APK_BASE/phone/release/app-phone-armeabi-v7a-release.apk" "$REPO_ROOT/release-dist/watchkitty-android-armeabi-v7a.apk"
    [[ -f "$APK_BASE/phone/release/app-phone-x86_64-release.apk" ]]      && cp "$APK_BASE/phone/release/app-phone-x86_64-release.apk"      "$REPO_ROOT/release-dist/watchkitty-android-x86_64.apk"
    [[ -f "$APK_BASE/tv/release/app-tv-universal-release.apk" ]]         && cp "$APK_BASE/tv/release/app-tv-universal-release.apk"         "$REPO_ROOT/release-dist/watchkitty-android-tv.apk"
    [[ -f "$APK_BASE/tv/release/app-tv-armeabi-v7a-release.apk" ]]       && cp "$APK_BASE/tv/release/app-tv-armeabi-v7a-release.apk"       "$REPO_ROOT/release-dist/watchkitty-android-tv-armeabi-v7a.apk"
    [[ -f "$APK_BASE/tv/release/app-tv-arm64-v8a-release.apk" ]]         && cp "$APK_BASE/tv/release/app-tv-arm64-v8a-release.apk"         "$REPO_ROOT/release-dist/watchkitty-android-tv-arm64-v8a.apk"
  else
    gradle assemblePhoneDebug assembleTvDebug --no-daemon
  fi
else
  echo "Native .so libraries staged in android/app/src/main/jniLibs/. Install Gradle 9.1+ or open android/ in Android Studio to package the APKs."
fi
