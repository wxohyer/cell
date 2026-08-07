#!/usr/bin/env sh
set -eu

project_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_root/app/web_eui_test"

# Trunk expects NO_COLOR to be a boolean rather than the commonly used `1`.
if [ "${NO_COLOR-}" = "1" ]; then
    export NO_COLOR=true
fi

exec trunk serve

