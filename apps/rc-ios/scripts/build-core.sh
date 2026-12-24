#!/usr/bin/env bash
# Builds the Rust engine (crates/rc-ios) for iOS devices and the selected simulator and packs
# both into apps/rc-ios/build/RcCore.xcframework. Run on macOS with Xcode and rustup.
#
#   apps/rc-ios/scripts/build-core.sh            # release build
#   PROFILE=dev apps/rc-ios/scripts/build-core.sh  # faster debug build
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
APP="$ROOT/apps/rc-ios"
PROFILE="${PROFILE:-ios-dist}"
OUT_DIR="$([ "$PROFILE" = dev ] && echo debug || echo "$PROFILE")"
ET_DIR="${RC_EASYTIER_DIR:-$ROOT/../rc-easytier-plugin}"
ET_PROFILE="${ET_PROFILE:-release}"
ET_OUT_DIR="$([ "$ET_PROFILE" = dev ] && echo debug || echo "$ET_PROFILE")"
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-15.0}"

if [ ! -f "$ET_DIR/rc-easytier/Cargo.toml" ]; then
  echo "error: rc-easytier source not found at $ET_DIR (set RC_EASYTIER_DIR)" >&2
  exit 1
fi

if ! "${PROTOC:-protoc}" --version; then
  echo "error: EasyTier requires protoc (brew install protobuf or set PROTOC)" >&2
  exit 1
fi

LOCKED="${CARGO_LOCKED:---locked}"
ET_LOCKED=""
if [ -f "$ET_DIR/Cargo.lock" ]; then
  ET_LOCKED="$LOCKED"
fi

case "${IOS_SIM_TARGET:-$(uname -m)}" in
  arm64) SIM_TARGET=aarch64-apple-ios-sim ;;
  x86_64) SIM_TARGET=x86_64-apple-ios ;;
  *) SIM_TARGET="${IOS_SIM_TARGET:?Unsupported simulator architecture}" ;;
esac
echo "Building the simulator slice for $SIM_TARGET"

# Rust iOS cdylib targets emit `___chkstk_darwin` stack-probe calls; link Xcode's clang_rt archive.
CLANG_BIN="$(xcrun --find clang)"
TOOLCHAIN_USR="${CLANG_BIN%/bin/clang}"
CLANG_RT_DIR="$(cd "${TOOLCHAIN_USR}/lib/clang" && cd "$(ls | sort -V | tail -1)/lib/darwin" && pwd)"
SIM_SDK="$(xcrun --sdk iphonesimulator --show-sdk-path)"

cd "$ROOT"
for target in aarch64-apple-ios "$SIM_TARGET"; do
  rustup target add "$target" >/dev/null
  cargo build $LOCKED --profile "$PROFILE" -p rc-ios --target "$target"
done

build_easytier_slice() {
  local target="$1"
  local rt_lib="$2"
  local bindgen_args="$3"
  local et_rustflags="${RUSTFLAGS:-} -C link-arg=-L${CLANG_RT_DIR} -C link-arg=-l${rt_lib} -C link-arg=-Wl,-install_name,@rpath/RcEasyTier.framework/RcEasyTier"
  echo "Building built-in EasyTier (rc-easytier) for $target"
  (
    cd "$ET_DIR"
    if [ -n "$bindgen_args" ]; then
      BINDGEN_EXTRA_CLANG_ARGS="$bindgen_args" RUSTFLAGS="$et_rustflags" \
        cargo build $ET_LOCKED --profile "$ET_PROFILE" -p rc-easytier --lib --target "$target"
    else
      RUSTFLAGS="$et_rustflags" \
        cargo build $ET_LOCKED --profile "$ET_PROFILE" -p rc-easytier --lib --target "$target"
    fi
  )
}

build_easytier_slice "aarch64-apple-ios" "clang_rt.ios" ""
case "$SIM_TARGET" in
  aarch64-apple-ios-sim)
    build_easytier_slice "$SIM_TARGET" "clang_rt.iossim" \
      "--target=arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}-simulator -isysroot ${SIM_SDK}"
    ;;
  x86_64-apple-ios)
    build_easytier_slice "$SIM_TARGET" "clang_rt.iossim" \
      "--target=x86_64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}-simulator -isysroot ${SIM_SDK}"
    ;;
  *)
    build_easytier_slice "$SIM_TARGET" "clang_rt.iossim" ""
    ;;
esac

stage_easytier_framework() {
  local dylib="$1"
  local fw_dir="$2"
  local platform="$3"
  mkdir -p "$fw_dir"
  cp "$dylib" "$fw_dir/RcEasyTier"
  install_name_tool -id "@rpath/RcEasyTier.framework/RcEasyTier" "$fw_dir/RcEasyTier"
  cat > "$fw_dir/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>RcEasyTier</string>
  <key>CFBundleIdentifier</key>
  <string>com.rc.ios.easytier</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>RcEasyTier</string>
  <key>CFBundlePackageType</key>
  <string>FMWK</string>
  <key>CFBundleShortVersionString</key>
  <string>1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>MinimumOSVersion</key>
  <string>${IPHONEOS_DEPLOYMENT_TARGET}</string>
  <key>CFBundleSupportedPlatforms</key>
  <array>
    <string>${platform}</string>
  </array>
</dict>
</plist>
EOF
}

rm -rf "$APP/build/RcCore.xcframework" "$APP/build/RcEasyTier.xcframework" "$APP/build/easytier-stage"
mkdir -p "$APP/build"
xcodebuild -create-xcframework \
  -library "target/aarch64-apple-ios/$OUT_DIR/librc_ios.a" -headers "$APP/RcCore/include" \
  -library "target/$SIM_TARGET/$OUT_DIR/librc_ios.a" -headers "$APP/RcCore/include" \
  -output "$APP/build/RcCore.xcframework"

STAGE="$APP/build/easytier-stage"
stage_easytier_framework "$ET_DIR/target/aarch64-apple-ios/$ET_OUT_DIR/librc_easytier.dylib" \
  "$STAGE/device/RcEasyTier.framework" "iPhoneOS"
stage_easytier_framework "$ET_DIR/target/$SIM_TARGET/$ET_OUT_DIR/librc_easytier.dylib" \
  "$STAGE/sim/RcEasyTier.framework" "iPhoneSimulator"
xcodebuild -create-xcframework \
  -framework "$STAGE/device/RcEasyTier.framework" \
  -framework "$STAGE/sim/RcEasyTier.framework" \
  -output "$APP/build/RcEasyTier.xcframework"
rm -rf "$STAGE"

ls -l "target/aarch64-apple-ios/$OUT_DIR/librc_ios.a" "$ET_DIR/target/aarch64-apple-ios/$ET_OUT_DIR/librc_easytier.dylib"
