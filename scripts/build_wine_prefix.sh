#!/usr/bin/env bash
# Build a MINIMAL Wine prefix for FreeView 8BF plugin support.
# NO wineboot --init (that copies 500MB of DLLs).
# We manually create only what's needed: registry + our DLLs.
# Target size: ~2-5 MB.

set -euo pipefail

PREFIX_DIR="${1:-/home/jonathan/freeview-rust/wine-prefix}"
WINE_BIN="${WINE:-wine}"

echo "Creating MINIMAL Wine prefix at $PREFIX_DIR"
export WINEPREFIX="$PREFIX_DIR"
export WINEARCH=win32
# Force Wine builtin DLLs for all system libraries
export WINEDLLOVERRIDES="msvcrt=n,b;msvcr100=n,b;msvcp100=n,b;kernel32=n,b;user32=n,b;gdi32=n,b;advapi32=n,b;ntdll=n,b;ole32=n,b;rpcrt4=n,b;version=n,b;shell32=n,b;shlwapi=n,b;comctl32=n,b;comdlg32=n,b;winspool=n,b;winmm=n,b;ws2_32=n,b;iphlpapi=n,b;crypt32=n,b;secur32=n,b;oleaut32=n,b"

# Clean any existing prefix
rm -rf "$PREFIX_DIR"

# Create minimal directory structure
mkdir -p "$PREFIX_DIR/dosdevices"
mkdir -p "$PREFIX_DIR/drive_c/windows/system32"
mkdir -p "$PREFIX_DIR/drive_c/windows/temp"

# Create minimal dosdevices
ln -sfn ../drive_c "$PREFIX_DIR/dosdevices/c:"
ln -sfn / "$PREFIX_DIR/dosdevices/z:"

# Create minimal registry files
cat > "$PREFIX_DIR/system.reg" <<'REG'
WINE REGISTRY Version 2
;; All keys relative to \\Machine

[Software\\Wine\\WineConfig]
"WindowsVersion"="win10"

[System\\CurrentControlSet\\Control\\Session Manager\\Environment]
"PATH"="C:\\windows\\system32;C:\\windows;C:\\windows\\system32\\wbem"
"TEMP"="C:\\windows\\temp"
"TMP"="C:\\windows\\temp"

[System\\CurrentControlSet\\Services\\WineBus]
"Start"=dword:00000003
"Type"=dword:00000001

[Software\\Wine\\DllOverrides]
"msvcrt"="native,builtin"
"msvcr100"="native,builtin"
"msvcp100"="native,builtin"
"kernel32"="builtin"
"user32"="builtin"
"gdi32"="builtin"
"advapi32"="builtin"
"ntdll"="builtin"
"ole32"="builtin"
"rpcrt4"="builtin"
"version"="builtin"
"shell32"="builtin"
"shlwapi"="builtin"
"comctl32"="builtin"
"comdlg32"="builtin"
"winspool"="builtin"
"winmm"="builtin"
"ws2_32"="builtin"
"iphlpapi"="builtin"
"crypt32"="builtin"
"secur32"="builtin"
"oleaut32"="builtin"
REG

cat > "$PREFIX_DIR/user.reg" <<'REG'
WINE REGISTRY Version 2
;; All keys relative to \\User\\S-1-5-21-0-0-0-1000

[Software\\Wine\\DllOverrides]
"msvcrt"="native,builtin"
"msvcr100"="native,builtin"
"msvcp100"="native,builtin"

[Control Panel\\Desktop]
"LogPixels"=dword:00000060

[Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Shell Folders]
"Desktop"="C:\\users\\user\\Desktop"
"My Documents"="C:\\users\\user\\My Documents"

[Software\\Wine\\WineConfig]
"WindowsVersion"="win10"
REG

cat > "$PREFIX_DIR/userdef.reg" <<'REG'
WINE REGISTRY Version 2
;; Default user registry

[Software\\Wine\\DllOverrides]
"msvcrt"="native,builtin"
"msvcr100"="native,builtin"
"msvcp100"="native,builtin"
REG

# Copy our custom DLLs into the prefix's system32
SYSTEM32="$PREFIX_DIR/drive_c/windows/system32"
BUILD_DIR="/home/jonathan/freeview-rust/target/release"

echo "Copying custom DLLs..."
cp -v "$BUILD_DIR/Plugin.dll" "$SYSTEM32/"
cp -v "$BUILD_DIR/pspiHost.dll" "$SYSTEM32/"

# Create minimal win.ini / system.ini
cat > "$PREFIX_DIR/drive_c/windows/win.ini" <<'INI'
[Desktop]
Wallpaper=
TileWallpaper=0
WallpaperStyle=0
Pattern=

[fonts]
INI

cat > "$PREFIX_DIR/drive_c/windows/system.ini" <<'INI'
[386Enh]
woafont=dosapp.fon
EGAVGA=vgasys.fon

[drivers]
wavemapper=msacm32.drv
midi=wdmaud.drv
midi1=wdmaud.drv
aux=wdmaud.drv
mixer=wdmaud.drv
INI

# Show final size
du -sh "$PREFIX_DIR"
echo "Wine prefix ready at $PREFIX_DIR"
echo "To use: WINEPREFIX=$PREFIX_DIR wine /path/to/freeview.exe"