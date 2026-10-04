#!/bin/sh
# Optional OIDN dependency, pinned and cached only inside this experiment's target/.
set -eu

if [ "$(uname -s)" != Darwin ] || [ "$(uname -m)" != arm64 ]; then
    echo 'This setup script currently provides macOS arm64 only.' >&2
    echo 'On another native platform set RAYTRACE_OIDN_LIBRARY to an OIDN 2 library.' >&2
    exit 1
fi

raytrace_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cache="$raytrace_root/target/oidn"
package=oidn-2.5.1.arm64.macos
digest=98e0aca8e7ab69e9f4f0191582a500fd8b0d9085d68662f18ab6469e934a6efd
url="https://github.com/RenderKit/oidn/releases/download/v2.5.1/$package.tar.gz"
library="$cache/$package/lib/libOpenImageDenoise.dylib"
marker="$cache/$package/.raytrace-verified-sha256"

if [ -f "$library" ] && [ -f "$marker" ] && [ "$(cat "$marker")" = "$digest" ]; then
    printf 'OIDN 2.5.1 already cached: %s\n' "$library"
    exit 0
fi
mkdir -p "$cache"
temporary=$(mktemp -d "$cache/.download.XXXXXXXX")
trap 'rm -rf -- "$temporary"' EXIT HUP INT TERM
archive="$temporary/$package.tar.gz"
curl --fail --location --retry 3 --connect-timeout 30 --output "$archive" "$url"
actual=$(shasum -a 256 "$archive" | awk '{print $1}')
if [ "$actual" != "$digest" ]; then
    printf 'OIDN SHA256 mismatch: expected %s, received %s\n' "$digest" "$actual" >&2
    exit 1
fi
tar -xzf "$archive" -C "$temporary"
if [ ! -f "$temporary/$package/lib/libOpenImageDenoise.dylib" ]; then
    echo 'Verified OIDN archive has an unexpected library layout.' >&2
    exit 1
fi
if [ -e "$cache/$package" ]; then
    echo "Existing incomplete cache preserved: $cache/$package" >&2
    echo 'Move that directory aside and run this script again.' >&2
    exit 1
fi
printf '%s\n' "$digest" > "$temporary/$package/.raytrace-verified-sha256"
mv "$temporary/$package" "$cache/$package"
printf 'OIDN 2.5.1 cached: %s\nRestart Raytrace if it is already running.\n' "$library"
