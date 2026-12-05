# FreeView

A working, tested milestone for an IrfanView 4.76.0.0 reconstruction in Rust. **This is not yet feature-complete IrfanView parity or a port of every plugin.** Unsupported operations return errors instead of reporting success.

## Build and run

```sh
cargo build --release
./target/release/freeview [image-file]
./target/release/freeview --help
./target/release/freeview --version
```

Examples:

```sh
./target/release/freeview input.bmp /resize=(800,600) /aspectratio /resample /convert=output.png
./target/release/freeview input.bmp /convert=output.qoi
./target/release/freeview /multitif=(pages.tif,first.png,second.png)
./target/release/freeview /multipdf=(pages.pdf,first.png,second.png)
./target/release/freeview /panorama=(1,left.png,right.png) /convert=panorama.png
./target/release/freeview input.jpg /info=metadata.txt /fullinfo
cargo run -p fv_slideshow --bin create -- target/release/freeview slideshow.exe 3000 1 0 first.png second.png
```

## Implemented and verified

- Native `eframe` GUI: open/save, list navigation, cached thumbnails, fit/original/manual zoom, crop selection, fullscreen, configurable timed slideshow, image transforms, brightness/contrast/gamma dialog, auto contrast, ten effects, channel swaps, IPTC metadata editing, ICC conversion, `.cube` film LUTs with intensity, brush/line/eraser/color-picker/rectangle/ellipse/flood-fill painting and styled text placement, Photoshop 8BF filters with native dialogs, FTP upload/download, SMTP image email, SANE scanning with backend option fallback, CUPS printing with hold/cancel, ISO creation and cdrecord burning with simulation, PNG optimization, OCR, video playback, and video export.
- Ordered CLI operations: crop, pixel/percentage/side resize, aspect ratio, resampling, rotation, flips, inversion, grayscale, brightness, contrast, gamma, effects, color replacement, black/white swapping, DPI, output patterns, screen capture, and GUI startup options.
- Pure Rust codecs: QOI, PCX, XBM, XPM, WBMP, JPEG XL, JP2/J2K, XCF, DICOM, MNG, APNG, PDF, DjVu, FLIF, JPEG-LS, JPEG XR, WSQ, and DXF (lines, polylines with bulge arcs, circles, circular/elliptical arcs, filled faces, points, and text). Core `image` codecs cover AVIF, BMP, DDS, EXR, GIF, HDR, ICO, JPEG, PNG, PNM, TGA, TIFF, and WebP; SVG uses `resvg`.
- Real multipage TIFF/PDF output, indexed TIFF/GIF/APNG/PDF/DjVu/MNG/DICOM navigation, timed GIF/APNG and simple MNG playback with pause/resume, panorama, contact sheets, lossless JPEG rotation, OptiPNG optimization, X11 capture, ICC color transforms, video probing/poster frames/export, and LibRaw camera decoding (DNG verified).
- Standalone slideshow executables with embedded images, timing, fullscreen, and close-after-last options; the player extracts and runs them without external image paths.
- PostScript/EPS rendering, WPG/Photo CD/JPM backends, and FFmpeg fallback for additional inputs. External fallback currently selects the first frame unless a codec exposes page selection.
- EXIF/IPTC fields, JPEG COM, PNG text chunks, and metadata warnings in `/fullinfo` output; Unicode IPTC editing through the Options menu with unknown-dataset preservation; Tesseract OCR with selectable language through the GUI Options menu or F9.
- Windows `GetPlugInInfo`, `Read_QOI_W`, and `SaveQOI_W` compatibility exports. DIB conversion supports uncompressed 24-bit BGR and 32-bit BGRA buffers. The original plugin's paletted-alpha variant is not implemented.
- Native `libfv_plugin_runtime.so` exports 90 fixed-point, PackBits, pointer/handle, host-callback, file/fork, random, timing, geometry, trigonometric, square-root, rectangle, and scalar helpers, validated against reference vectors from the supplied Windows `Plugin.dll`. This is for newly compiled native plugins; existing Windows `.8bf` machine code still requires Wine/Windows or per-plugin porting.

Codec boundaries are explicit: XCF currently handles normal source-over layers without masks; MNG handles embedded PNG streams with mode-1 FRAM delays, while other framing modes and composition chunks return errors; FLIF handles single-frame 8-bit images; JPEG XL animation, JPEG-LS interleaved scans, JPEG XR deep/CMYK formats, encrypted PDFs, and unavailable DICOM transfer syntaxes return errors. JPM support is a backend path, not a complete compound-document implementation.

## External runtime dependencies

- FFmpeg/FFprobe/FFplay: fallback decoding, video inspection, playback, and selected encoders.
- ImageMagick: WPG, Photo CD, JPM, and delegate-dependent ECW/MrSID decoding, plus X11 screen capture (`import` and `xdotool`).
- Ghostscript: PostScript/EPS rendering and PDF append.
- `jpegtran`: lossless JPEG rotation.
- curl: FTP upload/download and SMTP email delivery; credentials are sent to curl through stdin rather than command-line arguments.
- CUPS (`lp`/`cancel`): print submission and cancellation, including held jobs.
- SANE (`scanimage`): device enumeration and bounded acquisition; unsupported resolution/mode options are retried without those options and reported.
- `xorriso`: ISO creation and real/simulated cdrecord burning; physical-drive writing is not covered by tests.
- Tesseract and its language data: OCR.
- LibRaw/libgomp: camera RAW decoding, forced to one OpenMP worker because LibRaw 0.22.3 crashed with multiple workers in this process.
- Photoshop 8BF: the MIT `pspiHost` backend and a matching-architecture `fv_8bf.exe`; non-Windows hosts also use Wine and `winepath`. Place `fv_8bf.exe`, `pspiHost.dll`, and `libunwind.dll` together. The development bundle is under `target/i686-pc-windows-gnullvm/release/`.
- Other implemented Rust codecs, image operations, TIFF/PDF output, and metadata parsing do not invoke those tools.

## Not yet implemented

Full parity remains open for DWG, unsupported DXF entities, native ECW/MrSID SDK integration, legacy Filter Factory runtime dependencies, and complete Photoshop SuitePea/channel-port support. Only the DNG camera path is verified; other RAW models and the remaining original Paint/font/tool dialogs remain unverified or incomplete.

Animation timing for formats other than GIF, APNG, and simple embedded-PNG MNG streams, the original 76 dialog workflows, every command-line option, and every original plugin ABI are also incomplete. Backend support must not be interpreted as proof of equivalent coverage for these formats.

## Verification

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
- `cargo test --workspace --no-fail-fast`: 247 tests across 87 suites
- `cargo test --workspace --release`: 247 tests across 87 suites
- `cargo test -p freeview --test gui_smoke`: launches the viewer on a virtual display and waits for its window (uses `xvfb-run` plus `xdotool`; skips when neither a virtual nor an explicit `FREEVIEW_GUI_SMOKE_DISPLAY` is available)
- Actual GUI slideshow timing/close, Sepia, brightness apply/reset/cancel, Adobe RGB conversion matching LittleCMS, brush/line/rectangle painting and styled text placement, and a 0.5-second 16×16 video export
- Real LibRaw DNG decode (64×64) and host routing without generic TIFF decoding
- Localhost FTP upload and SMTP delivery through their real GUI dialogs, with byte-identical payloads
- Standalone executable with two embedded images, preserved executable permissions, and successful no-argument playback/close
- Real `.cube` LUT selection and application through the GUI, producing the expected pixels
- Two distinct FFplay frames from a real video and automatic "Video playback finished" status
- Held CUPS print job submitted through the GUI and cancelled with no physical output
- Virtual SANE scan through the GUI, yielding a 640×480 PNG and reporting ignored resolution
- ISO created through the GUI and inspected with `xorriso`; no physical-drive write was attempted
- Real DXF opened in the viewer, rendering the expected red line and green circle
- Two-page PDF navigated with PageDown/PageUp, with correct page pixels and status
- Timed GIF alternated red/blue frames automatically and remained unchanged while paused
- Timed MNG alternated red/blue frames in both directions through the real viewer; FRAM delay and rejection tests cover one-shot, persistent, zero-rate, and unsupported-composition cases
- IPTC caption, author, copyright, and two keywords were entered through the real GUI and read back exactly through `/fullinfo`
- PopArt was selected through Image > Effects > Photoshop 8BF Filter, completed in its native Wine dialog, changed the viewer pixels, and marked the image unsaved
- `PATH=/home/jonathan/irfanview-tools/llvm-mingw-20261117-msvcrt-ubuntu-22.04-x86_64/bin:$PATH cargo check --workspace --target x86_64-pc-windows-gnu`
- `cargo build --workspace --release`
- Actual GUI launch and image rendering, plus F9 OCR on a real text image.
- QOI and PCX differential conversions against the installed IrfanView are byte-identical.
- IrfanView and the Rust host decode the same Rust-produced AVIF with at most one channel value of difference.
- Ghostscript validates generated PDFs; ImageMagick validates generated multipage TIFFs.

Current runtime captures are in `/home/jonathan/irfanview-evidence`. The installed IrfanView binaries and retained archived REA/tool records remain the primary reverse-engineering references. Ghidra pseudocode is analysis output, not original source. Codec and GUI verification does not establish behavioral equivalence for every original plugin.