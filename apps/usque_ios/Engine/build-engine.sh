#!/bin/bash
# Cross-compile crates/usque-ios (usque-app) for aarch64-apple-ios on Linux
# and package it as Engine/CUsqueIos.xcframework for SwiftPM.
set -euo pipefail

HERE_EARLY="$(cd "$(dirname "$0")" && pwd)"
USQUE_APP="${USQUE_APP:-$(cd "$HERE_EARLY/../../.." && pwd)}"
SWIFT_BIN="${SWIFT_BIN:-$HOME/workspace/tools/swift641/usr/bin}"
SDK_BUNDLE="${SDK_BUNDLE:-/root/.swiftpm/swift-sdks/darwin.artifactbundle}"
SYSROOT="$SDK_BUNDLE/Developer/Platforms/iPhoneOS.platform/Developer/SDKs/iPhoneOS.sdk"
TARGET="aarch64-apple-ios"
DEPLOY="17.0"
HERE="$(cd "$(dirname "$0")" && pwd)"
# Stable path: cmake caches compiler paths across runs.
WRAP="$HERE/.wrap"
mkdir -p "$WRAP"

for tool in clang clang++; do
  cat > "$WRAP/$tool" <<EOF
#!/bin/bash
exec "$SWIFT_BIN/$tool" -target arm64-apple-ios$DEPLOY -isysroot "$SYSROOT" -fuse-ld="$SDK_BUNDLE/toolset/bin/orig/ld64.lld" -Wl,-platform_version,ios,$DEPLOY,$DEPLOY -Wl,-arch,arm64 "\$@"
EOF
  chmod +x "$WRAP/$tool"
done

# cmake's iOS platform module resolves the SDK name via xcrun; provide a
# shim that answers with the extracted SDK path (no Xcode on Linux).
cat > "$WRAP/xcrun" <<EOF
#!/bin/bash
case "\$*" in
  *--show-sdk-path*) echo "$SYSROOT" ;;
  *--show-sdk-version*) echo "27.3" ;;
  *--find*) echo "$SWIFT_BIN/clang" ;;
  *) echo "$SYSROOT" ;;
esac
EOF
chmod +x "$WRAP/xcrun"
# cmake's Darwin module also probes for these; static-lib builds never
# actually need them, so no-op shims suffice.
for tool in install_name_tool codesign otool; do
  printf '#!/bin/bash\nexit 0\n' > "$WRAP/$tool"
  chmod +x "$WRAP/$tool"
done

export PATH="$WRAP:$HOME/.cargo/bin:$HOME/workspace/tools:$SWIFT_BIN:$PATH"
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-1.97.1-x86_64-unknown-linux-gnu}"
export CC_aarch64_apple_ios="$WRAP/clang"
export CXX_aarch64_apple_ios="$WRAP/clang++"
export AR_aarch64_apple_ios="$SWIFT_BIN/llvm-ar"
export RANLIB_aarch64_apple_ios="$SWIFT_BIN/llvm-ranlib"
# _DARWIN_C_SOURCE: BoringSSL compiles with -D_XOPEN_SOURCE=700, which
# hides u_int/u_char in the iOS SDK sys headers without it.
export CFLAGS_aarch64_apple_ios="-target arm64-apple-ios$DEPLOY -isysroot $SYSROOT -D_DARWIN_C_SOURCE"
export CXXFLAGS_aarch64_apple_ios="$CFLAGS_aarch64_apple_ios"
# cmake-based deps (boring-sys, quiche's BoringSSL)
export CMAKE_GENERATOR=Ninja
export CMAKE_SYSTEM_NAME=iOS
export CMAKE_OSX_SYSROOT="$SYSROOT"
export CMAKE_OSX_ARCHITECTURES=arm64
export CMAKE_OSX_DEPLOYMENT_TARGET="$DEPLOY"
export SDKROOT="$SYSROOT"
export IPHONEOS_DEPLOYMENT_TARGET="$DEPLOY"
export CARGO_TARGET_AARCH64_APPLE_IOS_LINKER="$WRAP/clang"

cd "$USQUE_APP"
cargo build -p usque-ios --release --target "$TARGET" "$@"

LIB="$USQUE_APP/target/$TARGET/release/libusque_ios.a"
test -f "$LIB"
echo "built: $LIB ($(du -h "$LIB" | cut -f1))"

# Package as xcframework (manual layout; no xcodebuild on Linux).
XCF="$HERE/CUsqueIos.xcframework"
SLICE="$XCF/ios-arm64"
rm -rf "$XCF"
mkdir -p "$SLICE/Headers"
cp "$LIB" "$SLICE/libusque_ios.a"
cp "$HERE/include/usque_ios.h" "$HERE/include/module.modulemap" "$SLICE/Headers/"
cat > "$XCF/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>AvailableLibraries</key>
	<array>
		<dict>
			<key>LibraryIdentifier</key>
			<string>ios-arm64</string>
			<key>LibraryPath</key>
			<string>libusque_ios.a</string>
			<key>HeadersPath</key>
			<string>Headers</string>
			<key>SupportedArchitectures</key>
			<array>
				<string>arm64</string>
			</array>
			<key>SupportedPlatform</key>
			<string>ios</string>
		</dict>
	</array>
	<key>CFBundlePackageType</key>
	<string>XFWK</string>
	<key>XCFrameworkFormatVersion</key>
	<string>1.0</string>
</dict>
</plist>
PLIST
echo "packaged: $XCF"
