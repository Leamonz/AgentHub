#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

if [[ "$(uname -s)" == "Darwin" && -z "${SDKROOT:-}" && -d "/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk" ]]; then
  export SDKROOT="/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk"
fi

cd "$ROOT_DIR"
exec npm run tauri -- build "$@"
