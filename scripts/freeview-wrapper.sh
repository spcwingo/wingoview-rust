#!/usr/bin/env bash
# FreeView launcher with optional Wine prefix for 8BF plugin support.
# 
# By default runs the native Linux binary (recommended).
# Use --wine flag to run under Wine with the user's Wine prefix for 8BF plugins.
#
# For 8BF support with Wine:
#   1. Install Wine (wine-11.0+)
#   2. Install IrfanView plugins in Wine prefix (e.g., ~/.wine/drive_c/Program Files (x86)/IrfanView/Plugins/)
#   3. Run: freeview --wine image.png
#
# Requirements for Wine mode:
#   - Wine 11.0+
#   - PLUGIN.dll and pspiHost.dll in Wine prefix's system32 (or IrfanView Plugins dir)
#   - Adobe 8BF plugins in Wine prefix's IrfanView/Plugins/Adobe 8BF/
#   - Filter Factory 8BF plugins in Wine prefix's IrfanView/Plugins/Filter Factory 8BF/

set -euo pipefail

# Resolve the directory containing this script
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
INSTALL_PREFIX="${SCRIPT_DIR%/bin}"

# Default paths (native)
FREEVIEW_BIN="$INSTALL_PREFIX/bin/freeview"

# Development mode fallback
if [[ ! -f "$FREEVIEW_BIN" ]]; then
    PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
    FREEVIEW_BIN="$PROJECT_ROOT/target/release/freeview"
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
    # Run under Wine with user's Wine prefix for 8BF plugins
    WINE_PREFIX="${WINEPREFIX:-$HOME/.wine}"
    if [[ ! -d "$WINE_PREFIX" ]]; then
        echo "Error: Wine prefix not found at $WINE_PREFIX" >&2
        echo "Set WINEPREFIX or create a Wine prefix with IrfanView plugins installed." >&2
        exit 1
    fi

    export WINEPREFIX="$WINE_PREFIX"
    export WINEARCH=win32
    export WINEDLLOVERRIDES="msvcrt=n,b;msvcr100=n,b;msvcp100=n,b;kernel32=n,b;user32=n,b;gdi32=n,b;advapi32=n,b;ntdll=n,b;ole32=n,b;rpcrt4=n,b;version=n,b;shell32=n,b;shlwapi=n,b;comctl32=n,b;comdlg32=n,b;winspool=n,b;winmm=n,b;ws2_32=n,b;iphlpapi=n,b;crypt32=n,b;secur32=n,b;oleaut32=n,b"

    # Use the Windows-compiled FreeView.exe if available, otherwise warn
    FREEVIEW_EXE="${FREEVIEW_BIN}.exe"
    if [[ ! -f "$FREEVIEW_EXE" ]]; then
        echo "Warning: Windows-compiled FreeView.exe not found at $FREEVIEW_EXE" >&2
        echo "For 8BF support, cross-compile FreeView for Windows (i686-pc-windows-gnu)." >&2
        echo "Falling back to native binary (8BF plugins will not work)." >&2
        exec "$FREEVIEW_BIN" "${ARGS[@]}"
    fi

    wineserver -f >/dev/null 2>&1
    wine "$FREEVIEW_EXE" "${ARGS[@]}"
    EXIT_CODE=$?
    wineserver -k >/dev/null 2>&1
    exit $EXIT_CODE
else
    # Run native Linux binary (recommended)
    exec "$FREEVIEW_BIN" "${ARGS[@]}"
fi