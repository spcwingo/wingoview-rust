#!/usr/bin/env bash
# FreeView launcher with bundled Wine prefix for 8BF plugin support.
# This script is installed alongside the freeview binary.

set -euo pipefail

# Resolve the directory containing this script
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# When installed, this is typically /usr/bin or /usr/local/bin
# The wine-prefix and libs are shipped relative to the install prefix.
INSTALL_PREFIX="${SCRIPT_DIR%/bin}"

# Paths
WINE_PREFIX="$INSTALL_PREFIX/share/freeview/wine-prefix"
FREEVIEW_BIN="$INSTALL_PREFIX/bin/freeview"
PLUGIN_DLLS_DIR="$WINE_PREFIX/drive_c/windows/system32"

# If running from source tree (development), adjust
if [[ ! -f "$FREEVIEW_BIN" ]]; then
    # Development mode: binary in target/release, prefix in project root
    PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
    FREEVIEW_BIN="$PROJECT_ROOT/target/release/freeview"
    WINE_PREFIX="$PROJECT_ROOT/wine-prefix"
    PLUGIN_DLLS_DIR="$WINE_PREFIX/drive_c/windows/system32"
fi

# Ensure Wine prefix exists
if [[ ! -d "$WINE_PREFIX" ]]; then
    echo "Wine prefix not found at $WINE_PREFIX" >&2
    echo "Run scripts/build_wine_prefix.sh to create it." >&2
    exit 1
fi

# Export Wine environment
export WINEPREFIX="$WINE_PREFIX"
export WINEARCH=win32
export WINEDLLOVERRIDES="msvcrt=n,b;msvcr100=n,b;msvcp100=n,b;kernel32=n,b;user32=n,b;gdi32=n,b;advapi32=n,b;ntdll=n,b;ole32=n,b;rpcrt4=n,b;version=n,b;shell32=n,b;shlwapi=n,b;comctl32=n,b;comdlg32=n,b;winspool=n,b;winmm=n,b;ws2_32=n,b;iphlpapi=n,b;crypt32=n,b;secur32=n,b;oleaut32=n,b"

# Ensure wineserver is running for the prefix
wineserver -p >/dev/null 2>&1 || wineserver -f >/dev/null 2>&1

# Verify critical DLLs exist
for dll in Plugin.dll pspiHost.dll; do
    if [[ ! -f "$PLUGIN_DLLS_DIR/$dll" ]]; then
        echo "Warning: $dll not found in Wine prefix" >&2
    fi
done

# Launch FreeView
# The binary must have .exe extension for Wine to recognize it
FREEVIEW_EXE="${FREEVIEW_BIN}.exe"
if [[ ! -f "$FREEVIEW_EXE" ]]; then
    cp "$FREEVIEW_BIN" "$FREEVIEW_EXE"
fi

# Pass through all arguments; if first arg is a Windows path, convert
ARGS=()
for arg in "$@"; do
    if [[ "$arg" =~ ^[A-Za-z]:\\ ]]; then
        # Convert Windows path to Unix path under drive_c
        win_path="${arg//\\//}"
        unix_path="$WINE_PREFIX/drive_c/${win_path:3}"
        ARGS+=("$unix_path")
    else
        ARGS+=("$arg")
    fi
done

exec wine "$FREEVIEW_EXE" "${ARGS[@]}"