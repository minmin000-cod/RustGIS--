#!/usr/bin/env bash
# Signs a RustGIS .hap with a Huawei-issued HarmonyOS signing material, so `hdc install` and a
# phone accept it. (An unsigned HAP is only useful for inspecting the package; HarmonyOS refuses
# to install it.)
#
#   apps/rustgis-mobile/sign-hap.sh [unsigned.hap] [--out signed.hap]
#
# Signing material (all Huawei-issued, see HARMONYOS-ADAPTATION.md §7):
#   HARMONY_KEYSTORE      .p12/.jks keystore holding the app's signing key
#   HARMONY_KEY_ALIAS     key alias inside the keystore (e.g. "debugKey" / "releaseKey")
#   HARMONY_KEYSTORE_PWD  keystore password
#   HARMONY_KEY_PWD       key password (optional: the keystore password when unset)
#   HARMONY_APP_CERT      app signing certificate (.cer)
#   HARMONY_PROFILE       provision profile (.p7b) issued for this bundleName
#                         (org.rustgis.mobile.harmony in module.json5 / AppScope/app.json5)
#   HARMONY_SIGN_ALG      SHA256withECDSA (default) or SHA256withRSA
#   HARMONY_SIGN_CODE     1 (default) signs code inside the HAP too
#   HARMONY_COMPATIBLE_VERSION  minimum API level recorded in the signature (default: 26)
#
# Alternative, for a logged-in Huawei account with DevEco Studio: open the staging project
# ($HARMONY_OUT) in DevEco Studio and use File > Project Structure > Signing Configs >
# Automatically generate signature, or select the material above in a manual signing config.
set -euo pipefail

usage() { sed -n '2,22p' "$0" | sed 's/^# \{0,1\}//'; }

in_hap=
out_hap=
while [ $# -gt 0 ]; do
    case $1 in
        -h | --help) usage; exit 0 ;;
        --out)
            [ $# -ge 2 ] || { echo "sign-hap: --out needs a path" >&2; exit 1; }
            out_hap=$2
            shift 2
            ;;
        *)
            if [ -n "$in_hap" ]; then
                echo "sign-hap: unexpected argument $1 (try --help)" >&2
                exit 1
            fi
            in_hap=$1
            shift
            ;;
    esac
done

to_unix() { if command -v cygpath >/dev/null 2>&1; then cygpath -u "$1"; else printf '%s\n' "$1"; fi; }
to_native() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s\n' "$1"; fi; }
need_var() { eval "value=\${$1:-}"; if [ -z "$value" ]; then echo "sign-hap: set $1 (try --help)" >&2; exit 1; fi; printf '%s' "$value"; }

for name in HARMONY_KEYSTORE HARMONY_KEY_ALIAS HARMONY_KEYSTORE_PWD HARMONY_APP_CERT HARMONY_PROFILE; do
    need_var "$name" >/dev/null
done

root=$(cd "$(dirname "$0")/../.." && pwd)
target_dir=$(to_unix "${CARGO_TARGET_DIR:-$root/target}")
out=$(to_unix "${HARMONY_OUT:-$target_dir/harmony}")

if [ -z "$in_hap" ]; then
    in_hap=$(find "$out/entry/build" -type f -name '*.hap' 2>/dev/null | head -n 1 || true)
    if [ -z "$in_hap" ]; then
        echo "sign-hap: no .hap under $out/entry/build: run build-hap.sh first or pass the .hap path" >&2
        exit 1
    fi
fi
if [ ! -f "$in_hap" ]; then
    echo "sign-hap: $in_hap isn't there" >&2
    exit 1
fi
if [ -z "$out_hap" ]; then
    out_hap=${in_hap%-unsigned.hap}-signed.hap
    if [ "$out_hap" = "$in_hap" ]; then
        out_hap=${in_hap%.hap}-signed.hap
    fi
fi

if [ -z "${DEVECO_SDK_HOME:-}" ]; then
    for guess in "/d/DevEco Studio/sdk" "$HOME/DevEco Studio/sdk" "/opt/DevEco Studio/sdk" \
        "/Applications/DevEco-Studio.app/Contents/sdk"; do
        if [ -d "$guess/default" ]; then DEVECO_SDK_HOME=$guess; break; fi
    done
fi
if [ -z "${DEVECO_SDK_HOME:-}" ] || [ ! -d "$(to_unix "$DEVECO_SDK_HOME")/default" ]; then
    echo "sign-hap: can't find the HarmonyOS SDK: set DEVECO_SDK_HOME" >&2
    exit 1
fi
sdk=$(to_unix "$DEVECO_SDK_HOME")
tool=$sdk/default/openharmony/toolchains/lib/hap-sign-tool.jar
if [ ! -f "$tool" ]; then
    echo "sign-hap: hap-sign-tool.jar is missing under $sdk/default/openharmony/toolchains/lib" >&2
    exit 1
fi
java=
for candidate in "$(to_unix "$(dirname "$sdk")")/jbr/bin/java" "$(to_unix "$(dirname "$sdk")")/jbr/bin/java.exe" java; do
    if command -v "$candidate" >/dev/null 2>&1; then java=$candidate; break; fi
done
if [ -z "$java" ]; then
    echo "sign-hap: no java found (DevEco Studio ships one in jbr; else set PATH)" >&2
    exit 1
fi

key_pwd=${HARMONY_KEY_PWD:-$HARMONY_KEYSTORE_PWD}
alg=${HARMONY_SIGN_ALG:-SHA256withECDSA}
sign_code=${HARMONY_SIGN_CODE:-1}
compatible=${HARMONY_COMPATIBLE_VERSION:-26}

for file in "$HARMONY_KEYSTORE" "$HARMONY_APP_CERT" "$HARMONY_PROFILE"; do
    if [ ! -f "$(to_unix "$file")" ]; then
        echo "sign-hap: $file isn't there" >&2
        exit 1
    fi
done

echo "sign-hap: signing $(basename "$in_hap") -> $(basename "$out_hap")"
"$java" -jar "$(to_native "$tool")" sign-app \
    -mode localSign \
    -keyAlias "$HARMONY_KEY_ALIAS" \
    -keyPwd "$key_pwd" \
    -keystorePwd "$HARMONY_KEYSTORE_PWD" \
    -signAlg "$alg" \
    -appCertFile "$(to_native "$HARMONY_APP_CERT")" \
    -profileFile "$(to_native "$HARMONY_PROFILE")" \
    -inFile "$(to_native "$in_hap")" \
    -outFile "$(to_native "$out_hap")" \
    -compatibleVersion "$compatible" \
    -signCode "$sign_code" \
    -pwdInputMode 0

if [ ! -f "$(to_unix "$out_hap")" ]; then
    echo "sign-hap: the signer reported no error but $out_hap wasn't written" >&2
    exit 1
fi
echo "sign-hap: $out_hap"
echo "sign-hap: install with: hdc install -r \"$(to_native "$out_hap")\""