#!/usr/bin/env bash
# FreeView launcher with optional Wine prefix for 8BF plugin support.
# 
# By default runs the native Linux binary (recommended).
# Use --wine flag to run under Wine with the bundled prefix for 8BF plugins.

set -euo pipefail

# Resolve the directory containing this script
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
INSTALL_PREFIX="${SCRIPT_DIR%/bin}"

# Default paths (native)
WINE_PREFIX="$INSTALL_PREFIX/share/freeview/wine-prefix"
FREEVIEW_BIN="$INSTALL_PREFIX/bin/freeview"

# Development mode fallback
if [[ ! -f "$FREEVIEW_BIN" ]]; then
    PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
    FREEVIEW_BIN="$PROJECT_ROOT/target/release/freeview"
    WINE_PREFIX="$PROJECT_ROOT/wine-prefix"
fi

# Check for --wine flag
USE_WINE=false
ARGS=()
for arg in "$@"; do
    if [[ "$arg" == "--wine" ]]; then
        USE_WINE=true
    else
        ARGS+=("$arg")
    fi
done

if [[ "$USE_WINE" == "true" ]]; then
    # Run under Wine with bundled prefix for 8BF plugins
    if [[ ! -d "$WINE_PREFIX" ]]; then
        echo "Wine prefix not found at $WINE_PREFIX" >&2
        echo "Run scripts/build_wine_prefix.sh to create it." >&2
        exit 1
    fi

    export WINEPREFIX="$WINE_PREFIX"
    export WINEARCH=win32
    export WINEDLLOVERRIDES="msvcrt=n,b;msvcr100=n,b;msvcp100=n,b;kernel32=n,b;user32=n,b;gdi32=n,b;advapi32=n,b;ntdll=n,b;ole32=n,b;rpcrt4=n,b;version=n,b;shell32=n,b;shlwapi=n,b;comctl32=n,b;comdlg32=n,b;winspool=n,b;winmm=n,b;ws2_32=n,b;iphlpapi=n,b;crypt32=n,b;secur32=n,b;oleaut32=n,b"

    wineserver -f >/dev/null 2>&1

    FREEVIEW_EXE="${FREEVIEW_BIN}.exe"
    if [[ ! -f "$FREEVIEW_EXE" ]]; then
        cp "$FREEVIEW_BIN" "$FREEVIEW_EXE"
    fi

    wine "$FREEVIEW_EXE" "${ARGS[@]}"
    EXIT_CODE=$?
    wineserver -k >/dev/null 2>&1
    exit $EXIT_CODE
else
    # Run native Linux binary (recommended)
    exec "$FREEVIEW_BIN" "${ARGS[@]}"
fi