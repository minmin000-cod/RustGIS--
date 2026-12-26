#!/usr/bin/env bash
# Builds RustGIS for HarmonyOS NEXT as a .hap package.
#
#   apps/rustgis-mobile/build-hap.sh [--debug] [--skip-rust] [--staging-only]
#
# What it does:
#   1. Builds the Rust shell for aarch64-unknown-linux-ohos (the target HarmonyOS NEXT devices
#      run; rustc reports it as target_os="linux", target_env="ohos", which is why every
#      HarmonyOS-only branch in this tree is gated `target_env = "ohos"`). Needs the Rust target
#      installed: `rustup target add aarch64-unknown-linux-ohos`. Native C dependencies
#      (aws-lc-sys) are cross-compiled with the SDK's OHOS CMake toolchain file and Ninja.
#   2. Lays out a hvigor project under $HARMONY_OUT (default <cargo target dir>/harmony) from
#      the sources here: module.json5, harmony/ (ArkTS + the N-API shim), the icons build.rs
#      draws for HarmonyOS (`out/harmony/media`), and the Rust library in entry/libs/arm64-v8a.
#   3. Runs the DevEco Studio hvigor + OHOS NDK to build entry/src/main/cpp (the N-API shim,
#      which links the Rust library) and package the HAP.
#
# Environment:
#   DEVECO_SDK_HOME   DevEco Studio's sdk directory (default: found beside the tool, or
#                     /d/DevEco Studio/sdk on Windows and ~/DevEco Studio/sdk elsewhere).
#   HARMONY_OUT       Where the hvigor project and the .hap are written (default:
#                     $CARGO_TARGET_DIR/harmony). Keep it and CARGO_TARGET_DIR off the C: drive
#                     when the checkout is not there; this script writes nothing outside them.
#   HARMONY_RUST_LIB  An already-built librustgis_mobile.so to package instead of running cargo.
#   HARMONY_ICONS     A directory holding icon.png, startIcon.png and app_icon.png to use instead
#                     of finding them under target/<target>/<profile>/build (useful with
#                     --skip-rust).
#   HARMONY_TARGETS   The hvigor task to run (default: assembleHap).
#
# The HAP is unsigned. `sign-hap.sh` signs it with a Huawei-issued debug/release profile so
# `hdc install` accepts it on a device; DevEco Studio's automatic signing does the same when the
# staging project is opened with a Huawei account.
set -euo pipefail

profile=release
skip_rust=
staging_only=
for arg in "$@"; do
    case $arg in
        --debug) profile=debug ;;
        --skip-rust) skip_rust=1 ;;
        --staging-only) staging_only=1 ;;
        -h | --help)
            sed -n '2,32p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "build-hap: unknown argument $arg (try --help)" >&2
            exit 1
            ;;
    esac
done

root=$(cd "$(dirname "$0")/../.." && pwd)
here=$root/apps/rustgis-mobile
target=${HARMONY_TARGET:-aarch64-unknown-linux-ohos}
# Phone/tablet devices are arm64-v8a; DevEco's local emulator images are x86_64. Both Rust targets
# ship an OHOS std (rust-std-<version>-<target> from static.rust-lang.org), so the same sources build
# for either ABI.
case $target in
    aarch64-unknown-linux-ohos) abi=arm64-v8a ;;
    x86_64-unknown-linux-ohos) abi=x86_64 ;;
    *)
        echo "build-hap: unsupported HARMONY_TARGET $target (use aarch64-unknown-linux-ohos or x86_64-unknown-linux-ohos)" >&2
        exit 1
        ;;
esac

to_unix() {
    if command -v cygpath >/dev/null 2>&1; then cygpath -u "$1"; else printf '%s\n' "$1"; fi
}
to_native() {
    if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s\n' "$1"; fi
}

target_dir=${CARGO_TARGET_DIR:-$root/target}
case $target_dir in
    /* | [A-Za-z]:[/\\]*) target_dir=$(to_unix "$target_dir") ;;
    *) target_dir=$root/$target_dir ;;
esac
out=${HARMONY_OUT:-$target_dir/harmony}
out=$(to_unix "$out")
flag=
[ "$profile" = release ] && flag=--release

# --- the DevEco Studio SDK, node and hvigor ------------------------------------------------
if [ -z "${DEVECO_SDK_HOME:-}" ]; then
    for guess in "/d/DevEco Studio/sdk" "$HOME/DevEco Studio/sdk" "/opt/DevEco Studio/sdk" \
        "/Applications/DevEco-Studio.app/Contents/sdk"; do
        if [ -d "$guess/default" ]; then
            DEVECO_SDK_HOME=$guess
            break
        fi
    done
fi
if [ -z "${DEVECO_SDK_HOME:-}" ] || [ ! -d "$DEVECO_SDK_HOME/default" ]; then
    echo "build-hap: can't find the HarmonyOS SDK: set DEVECO_SDK_HOME to DevEco Studio's sdk directory" >&2
    exit 1
fi
DEVECO_SDK_HOME=$(to_unix "$DEVECO_SDK_HOME")
deveco_home=${DEVECO_HOME:-$(dirname "$DEVECO_SDK_HOME")}
ndk_bin=$DEVECO_SDK_HOME/default/openharmony/native/llvm/bin
hvigor_js=$deveco_home/tools/hvigor/bin/hvigorw.js
node_bin=
for candidate in "$deveco_home/tools/node/bin/node" "$deveco_home/tools/node/node.exe" \
    "$deveco_home/tools/node/bin/node.exe"; do
    if [ -f "$candidate" ]; then
        node_bin=$candidate
        break
    fi
done
if [ -z "$node_bin" ]; then
    node_bin=$(command -v node || true)
fi
if [ "$staging_only" = 1 ] || [ -z "$node_bin" ] || [ ! -f "$hvigor_js" ]; then
    [ "$staging_only" = 1 ] || { echo "build-hap: node or hvigorw.js not found under $deveco_home/tools (set DEVECO_HOME)" >&2; exit 1; }
fi

# --- 1. the Rust shell ----------------------------------------------------------------------
cargo_cmd=${HARMONY_CARGO:-cargo}
if [ -n "${RUSTUP_HOME:-}" ]; then
    # On Windows with several toolchains installed, the PATH's cargo may be the MSVC one, which
    # doesn't carry the aarch64-unknown-linux-ohos target. Prefer a GNU toolchain that has it.
    rustup_dir=$(to_unix "$RUSTUP_HOME")
    for tc in "$rustup_dir"/toolchains/*windows-gnu; do
        if [ -x "$tc/bin/cargo.exe" ] && [ -d "$tc/lib/rustlib/$target" ]; then
            cargo_cmd=$tc/bin/cargo.exe
            break
        fi
    done
fi
if [ -z "$skip_rust" ] && [ -z "${HARMONY_RUST_LIB:-}" ]; then
    sdk_native=$(to_native "$DEVECO_SDK_HOME")
    # cc-rs and CMake pass the sysroot as a plain flag value: a space in the SDK path ("DevEco
    # Studio") would split it. On Windows, reach the same SDK through a space-free junction under
    # the (non-project) target directory.
    case $sdk_native in
        *" "*)
            if command -v cygpath >/dev/null 2>&1; then
                link_dir=$target_dir/ohos-sdk
                link_unix=$(to_unix "$link_dir")
                if [ ! -d "$link_unix/default" ]; then
                    mkdir -p "$(dirname "$link_unix")"
                    link_win=$(to_native "$link_dir" | sed 's#/#\\#g')
                    sdk_win=$(printf '%s' "$sdk_native" | sed 's#/#\\#g')
                    MSYS2_ARG_CONV_EXCL='*' cmd.exe /c mklink /J "$link_win" "$sdk_win" >/dev/null || {
                        echo "build-hap: couldn't make the space-free SDK junction $link_dir -> $sdk_native" >&2
                        exit 1
                    }
                fi
                sdk_native=$(to_native "$link_dir")
            fi
            ;;
    esac
    ndk_native=$sdk_native/default/openharmony/native
    toolchain=$ndk_native/build/cmake/ohos.toolchain.cmake
    if [ ! -f "$(to_unix "$toolchain")" ]; then
        echo "build-hap: the SDK's OHOS CMake toolchain file is missing at $toolchain" >&2
        exit 1
    fi
    # Native C dependencies (aws-lc-sys, zstd-sys, ...) cross-compile through CMake/cc-rs: the
    # OHOS toolchain file points CMake at the SDK's clang/sysroot, and the cc-rs variables do the
    # same for crates that call the C compiler directly. Ninja is the generator DevEco uses.
    clang_native=$ndk_native/llvm/bin/clang.exe
    [ -f "$(to_unix "$clang_native")" ] || clang_native=$ndk_native/llvm/bin/clang
    target_key=$(printf '%s' "$target" | tr 'a-z-' 'A-Z_')
    clang_target=${target%-unknown-linux-ohos}-linux-ohos
    export CMAKE_TOOLCHAIN_FILE="$toolchain"
    export OHOS_ARCH=$abi
    export CMAKE_GENERATOR=Ninja
    export AWS_LC_SYS_CMAKE_GENERATOR=Ninja
    export "CC_${target//-/_}=$clang_native"
    export "CXX_${target//-/_}=$ndk_native/llvm/bin/clang++.exe"
    export "AR_${target//-/_}=$ndk_native/llvm/bin/llvm-ar.exe"
    export "CFLAGS_${target//-/_}=--target=$clang_target --sysroot=$ndk_native/sysroot"
    export "CXXFLAGS_${target//-/_}=--target=$clang_target --sysroot=$ndk_native/sysroot"
    # rustc's built-in linker for this target is the bare `cc`; point it at the NDK clang with the
    # OHOS target and sysroot (the SDK's shell wrapper around clang can't be run by rustc on Windows).
    export "CARGO_TARGET_${target_key}_LINKER=$clang_native"
    export "CARGO_TARGET_${target_key}_RUSTFLAGS=-C link-arg=--target=$clang_target -C link-arg=--sysroot=$ndk_native/sysroot"
    export PATH="$(to_unix "$ndk_native")/llvm/bin:$(to_unix "$ndk_native")/build-tools/cmake/bin:$PATH"
    if [ "$cargo_cmd" != cargo ]; then
        export PATH="$(dirname "$cargo_cmd"):$PATH"
    fi
    (cd "$root" && "$cargo_cmd" build $flag --locked --target "$target" -p rustgis-mobile --lib)
fi
rust_lib=${HARMONY_RUST_LIB:-$target_dir/$target/$profile/librustgis_mobile.so}
rust_lib=$(to_unix "$rust_lib")
if [ ! -f "$rust_lib" ]; then
    echo "build-hap: $rust_lib isn't there. Build the Rust shell first (cargo build $flag --locked --target $target -p rustgis-mobile --lib), or set HARMONY_RUST_LIB." >&2
    exit 1
fi

# --- 2. the app's icons (build.rs writes them for HarmonyOS) --------------------------------
icons=${HARMONY_ICONS:-}
if [ -z "$icons" ]; then
    icons=$(find "$target_dir/$target/$profile/build" -maxdepth 6 -type d -path '*rustgis-mobile*/out/harmony/media' 2>/dev/null | head -n 1 || true)
fi
icons=$(to_unix "${icons:-/nonexistent}")
for icon in icon.png startIcon.png app_icon.png; do
    if [ ! -f "$icons/$icon" ]; then
        echo "build-hap: $icons/$icon is missing: the icons come from apps/rustgis-mobile/build.rs when the Rust crate is built for $target; with --skip-rust set HARMONY_ICONS to a directory holding icon.png, startIcon.png and app_icon.png" >&2
        exit 1
    fi
done

# --- 3. the hvigor project, assembled beside the build output ------------------------------
# DevEco Studio's automatic signing writes .sign/sign-config.json5 into the staging project and
# stores the keystore/profile under ~/.ohos/config. Keep .sign across rebuilds so the HAP stays
# signed (the product below references signingConfig "default" only when that file is present).
has_sign=
sign_backup=
if [ -f "$out/.sign/sign-config.json5" ]; then
    has_sign=1
    sign_backup=$(mktemp -d)
    cp -R "$out/.sign" "$sign_backup/.sign"
fi
rm -rf "$out"
mkdir -p "$out/AppScope/resources/base/media" "$out/entry/src/main/resources/base/media" \
    "$out/entry/libs/$abi" "$out/hvigor"

cp -R "$here/harmony/AppScope/." "$out/AppScope/"
cp -R "$here/harmony/entry/src/main/ets" "$out/entry/src/main/ets"
cp -R "$here/harmony/entry/src/main/cpp" "$out/entry/src/main/cpp"
cp -R "$here/harmony/entry/src/main/resources/." "$out/entry/src/main/resources/"
cp "$here/module.json5" "$out/entry/src/main/module.json5"
cp "$icons/icon.png" "$out/entry/src/main/resources/base/media/icon.png"
cp "$icons/startIcon.png" "$out/entry/src/main/resources/base/media/startIcon.png"
cp "$icons/app_icon.png" "$out/AppScope/resources/base/media/app_icon.png"
cp "$rust_lib" "$out/entry/libs/$abi/librustgis_mobile.so"
# The release .so carries debug info from the workspace's Cargo profile; stripping the staged copy
# keeps the HAP a download-able size without touching the build output. (On Windows llvm-strip
# leaves the pre-strip file beside it as *.tmp0; it must not be packaged, hence the rm below.)
strip_bin=$DEVECO_SDK_HOME/default/openharmony/native/llvm/bin/llvm-strip
[ -x "$strip_bin" ] || strip_bin=$strip_bin.exe
if [ -x "$strip_bin" ]; then
    "$strip_bin" --strip-all "$out/entry/libs/$abi/librustgis_mobile.so" 2>/dev/null || true
fi
rm -f "$out/entry/libs/$abi/"*.tmp*

# HarmonyOS 26 (API 26) reads SDK versions as strings of the form <major>[.<minor>[.<patch>]]
# ("26.0.1", no "(26)" suffix); modelVersion 6.0.0 is what hvigor asks for at that API level.
target_sdk=${HARMONY_TARGET_SDK:-"26.0.1"}
compatible_sdk=${HARMONY_COMPATIBLE_SDK:-"26.0.0"}
if [ -n "$has_sign" ]; then
    cp -R "$sign_backup/.sign" "$out/.sign"
    rm -rf "$sign_backup"
    signing_field='        "signingConfig": "default",'
else
    signing_field=
fi
cat > "$out/build-profile.json5" <<EOF
{
  "app": {
    "products": [
      {
        "name": "default",
${signing_field}
        "targetSdkVersion": "$target_sdk",
        "compatibleSdkVersion": "$compatible_sdk",
        "runtimeOS": "HarmonyOS",
        "buildOption": {
          "strictMode": {
            "caseSensitiveCheck": true,
            "useNormalizedOHMUrl": true
          }
        }
      }
    ],
    "buildModeSet": [
      {
        "name": "debug"
      },
      {
        "name": "release"
      }
    ]
  },
  "modules": [
    {
      "name": "entry",
      "srcPath": "./entry"
    }
  ]
}
EOF
cat > "$out/oh-package.json5" <<'EOF'
{
  "modelVersion": "6.0.0",
  "description": "RustGIS on HarmonyOS",
  "dependencies": {},
  "devDependencies": {}
}
EOF
cat > "$out/hvigorfile.ts" <<'EOF'
import { appTasks } from '@ohos/hvigor-ohos-plugin';

export default {
  system: appTasks, /* Built-in plugin of Hvigor. It cannot be modified. */
  plugins: []       /* Custom plugin to extend the functionality of Hvigor. */
}
EOF
cat > "$out/hvigor/hvigor-config.json5" <<'EOF'
{
  "modelVersion": "6.0.0",
  "dependencies": {},
  "execution": {},
  "logging": {},
  "debugging": {},
  "nodeOptions": {}
}
EOF
cat > "$out/entry/build-profile.json5" <<EOF
{
  "apiType": "stageMode",
  "buildOption": {
    "externalNativeOptions": {
      "path": "./src/main/cpp/CMakeLists.txt",
      "arguments": "",
      "cppFlags": "",
      "abiFilters": [
        "$abi"
      ]
    },
    "resOptions": {
      "copyCodeResource": {
        "enable": false
      }
    }
  },
  "targets": [
    {
      "name": "default",
      "runtimeOS": "HarmonyOS"
    }
  ]
}
EOF
cat > "$out/entry/hvigorfile.ts" <<'EOF'
import { hapTasks } from '@ohos/hvigor-ohos-plugin';

export default {
  system: hapTasks, /* Built-in plugin of Hvigor. It cannot be modified. */
  plugins: []       /* Custom plugin to extend the functionality of Hvigor. */
}
EOF
cat > "$out/entry/oh-package.json5" <<'EOF'
{
  "name": "entry",
  "version": "1.0.0",
  "description": "RustGIS's entry module for HarmonyOS",
  "main": "",
  "author": "",
  "license": "",
  "dependencies": {}
}
EOF

if [ "$staging_only" = 1 ]; then
    echo "build-hap: hvigor project ready at $out (entry/libs/$abi/librustgis_mobile.so, sources and icons in place)"
    exit 0
fi

# --- 4. hvigor: N-API shim + ArkTS compile + HAP ------------------------------------------
# node.exe and hvigor read these as Windows paths when this script runs under Git Bash/MSYS.
export DEVECO_SDK_HOME=$(to_native "$DEVECO_SDK_HOME")
export JAVA_HOME=$(to_native "${JAVA_HOME:-$deveco_home/jbr}")
export NODE_HOME=$(to_native "$deveco_home/tools/node")
export PATH="$(to_unix "$JAVA_HOME")/bin:$(to_unix "$NODE_HOME"):$(to_unix "$NODE_HOME")/bin:$deveco_home/tools/ohpm/bin:$ndk_bin:$PATH"
build_mode=release
[ "$profile" = debug ] && build_mode=debug
tasks=${HARMONY_TARGETS:-assembleHap}
echo "build-hap: running hvigor ($tasks, $build_mode) in $out"
(
    cd "$out"
    "$node_bin" "$hvigor_js" --mode module -p product=default -p module=entry@default \
        -p buildMode="$build_mode" $tasks --no-daemon
)

hap=$(find "$out/entry/build" -type f -name '*.hap' 2>/dev/null | head -n 1 || true)
if [ -z "$hap" ]; then
    echo "build-hap: hvigor finished but no .hap turned up under $out/entry/build" >&2
    exit 1
fi
echo "build-hap: $hap"
if printf '%s' "$hap" | grep -q unsigned; then
    echo "build-hap: unsigned (sign it in DevEco Studio, or with the signing tools, before hdc install)" >&2
fi