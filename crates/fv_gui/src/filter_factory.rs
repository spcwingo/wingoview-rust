use eframe::egui;
use std::collections::HashSet;
use std::process::Command as StdCommand;
use std::sync::OnceLock;

/// Result of checking Filter Factory dependencies
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterFactoryStatus {
    Available,
    MissingPluginDll {
        plugin_dll_32: bool,
        plugin_dll_64: bool,
    },
    MissingMsvcrt10,
    MissingMultiple {
        plugin_dll_32: bool,
        plugin_dll_64: bool,
        msvcrt10: bool,
    },
}

static FILTER_FACTORY_STATUS: OnceLock<FilterFactoryStatus> = OnceLock::new();

/// Known paths where Filter Factory DLLs might be installed
pub const PLUGIN_DLL_NAMES: &[&str] = &["PLUGIN.dll", "plugin.dll"];
const MSVCRT10_NAMES: &[&str] = &["MSVCRT10.dll", "msvcrt10.dll"];

/// Search paths for Filter Factory DLLs
pub fn search_paths() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();

    // Current directory
    paths.push(std::path::PathBuf::from("$PROJECT_HOME"));
    // IrfanView / FreeView installation directories
    if let Ok(program_files) = std::env::var("ProgramFiles") {
        let pf = std::path::PathBuf::from(program_files);
        paths.push(pf.join("IrfanView"));
        paths.push(pf.join("IrfanView").join("Plugins"));
        paths.push(pf.join("IrfanView").join("Plugins32"));
        paths.push(
            pf.join("IrfanView")
                .join("Plugins")
                .join("Filter Factory 8BF"),
        );
        paths.push(
            pf.join("IrfanView")
                .join("Plugins32")
                .join("Filter Factory 8BF"),
        );
        paths.push(pf.join("FreeView"));
        paths.push(pf.join("FreeView").join("Plugins"));
        paths.push(pf.join("FreeView").join("Plugins32"));
    }

    if let Ok(program_files_x86) = std::env::var("ProgramFiles(x86)") {
        let pf = std::path::PathBuf::from(program_files_x86);
        paths.push(pf.join("IrfanView"));
        paths.push(pf.join("IrfanView").join("Plugins"));
        paths.push(pf.join("IrfanView").join("Plugins32"));
        paths.push(
            pf.join("IrfanView")
                .join("Plugins")
                .join("Filter Factory 8BF"),
        );
        paths.push(
            pf.join("IrfanView")
                .join("Plugins32")
                .join("Filter Factory 8BF"),
        );
        paths.push(pf.join("FreeView"));
        paths.push(pf.join("FreeView").join("Plugins"));
        paths.push(pf.join("FreeView").join("Plugins32"));
    }

    // Wine prefix
    if let Ok(wine_prefix) = std::env::var("WINEPREFIX") {
        paths.push(
            std::path::PathBuf::from(&wine_prefix)
                .join("drive_c")
                .join("Program Files")
                .join("IrfanView"),
        );
        paths.push(
            std::path::PathBuf::from(&wine_prefix)
                .join("drive_c")
                .join("Program Files")
                .join("IrfanView")
                .join("Plugins"),
        );
        paths.push(
            std::path::PathBuf::from(&wine_prefix)
                .join("drive_c")
                .join("Program Files")
                .join("IrfanView")
                .join("Plugins32"),
        );
        paths.push(
            std::path::PathBuf::from(&wine_prefix)
                .join("drive_c")
                .join("Program Files")
                .join("FreeView"),
        );
        paths.push(
            std::path::PathBuf::from(&wine_prefix)
                .join("drive_c")
                .join("Program Files")
                .join("FreeView")
                .join("Plugins"),
        );
        paths.push(
            std::path::PathBuf::from(&wine_prefix)
                .join("drive_c")
                .join("Program Files")
                .join("FreeView")
                .join("Plugins32"),
        );
    }

    // System directories
    if let Ok(windir) = std::env::var("WINDIR") {
        paths.push(std::path::PathBuf::from(&windir).join("System32"));
        paths.push(std::path::PathBuf::from(&windir).join("SysWOW64"));
    }

    paths
}

/// Get display strings for Filter Factory DLL install locations
pub fn get_install_locations_display() -> Vec<String> {
    let paths = search_paths();
    let mut unique = HashSet::new();
    let mut display = Vec::new();
    for path in paths {
        let s = path.to_string_lossy().to_string();
        if unique.insert(s.clone()) {
            display.push(s);
        }
    }
    display
}

/// Check for Filter Factory dependencies
pub fn check_filter_factory_deps() -> FilterFactoryStatus {
    let paths = search_paths();

    let mut plugin_dll_32 = false;
    let mut plugin_dll_64 = false;
    let mut msvcrt10_found = false;

    for path in &paths {
        for name in PLUGIN_DLL_NAMES {
            let full = path.join(name);
            if full.exists() {
                if path.to_string_lossy().contains("Program Files (x86)")
                    || path.to_string_lossy().contains("Plugins32")
                    || path.to_string_lossy().contains("SysWOW64")
                {
                    plugin_dll_32 = true;
                } else {
                    plugin_dll_64 = true;
                }
            }
        }

        for name in MSVCRT10_NAMES {
            let full = path.join(name);
            if full.exists() {
                msvcrt10_found = true;
            }
        }
    }

    let plugin_32_missing = !plugin_dll_32;
    let plugin_64_missing = !plugin_dll_64;
    let msvcrt10_missing = !msvcrt10_found;

    if plugin_32_missing || plugin_64_missing || msvcrt10_missing {
        FilterFactoryStatus::MissingMultiple {
            plugin_dll_32: plugin_32_missing,
            plugin_dll_64: plugin_64_missing,
            msvcrt10: msvcrt10_missing,
        }
    } else {
        FilterFactoryStatus::Available
    }
}

/// Get the cached status or compute it
pub fn filter_factory_status() -> &'static FilterFactoryStatus {
    FILTER_FACTORY_STATUS.get_or_init(check_filter_factory_deps)
}

/// Check if Filter Factory is available
pub fn is_filter_factory_available() -> bool {
    matches!(filter_factory_status(), FilterFactoryStatus::Available)
}

/// Get the Filter Factory status message for display
pub fn filter_factory_status_message() -> String {
    match filter_factory_status() {
        FilterFactoryStatus::Available => "Filter Factory plugins are available".to_string(),
        FilterFactoryStatus::MissingPluginDll { .. } => {
            "Filter Factory runtime (PLUGIN.dll) not found".to_string()
        }
        FilterFactoryStatus::MissingMsvcrt10 => {
            "Visual C++ 1.0 runtime (MSVCRT10.dll) not found".to_string()
        }
        FilterFactoryStatus::MissingMultiple {
            plugin_dll_32,
            plugin_dll_64,
            msvcrt10,
        } => {
            let mut parts = Vec::new();
            if *plugin_dll_32 {
                parts.push("PLUGIN.dll (32-bit)");
            }
            if *plugin_dll_64 {
                parts.push("PLUGIN.dll (64-bit)");
            }
            if *msvcrt10 {
                parts.push("MSVCRT10.dll (Visual C++ 1.0 runtime)");
            }
            format!("Missing Filter Factory dependencies: {}", parts.join(", "))
        }
    }
}

/// Official download URLs for legitimate sources
pub struct FilterFactoryDownloadUrls;

impl FilterFactoryDownloadUrls {
    /// Microsoft's official Visual C++ Redistributables page
    /// MSVCRT10.dll is from Visual C++ 1.0 (1993) - may not be available from Microsoft anymore
    pub const MICROSOFT_VC_REDIST: &'static str =
        "https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist";

    /// Adobe's Filter Factory SDK (official source for PLUGIN.dll)
    pub const ADOBE_FILTER_FACTORY_SDK: &'static str =
        "https://developer.adobe.com/photoshop/sdk.html";

    /// dllme.com (unofficial, legal gray area - user assumes all responsibility)
    pub const PLUGIN_DLL: &'static str =
        "https://www.dllme.com/dll/files/plugin/bf54f71aa463b14baef938f0f01ea25e";
    pub const PSPI_HOST_DLL: &'static str =
        "https://www.dllme.com/dll/files/pspihost/60db8e43b709c2eef22713085fac8b09";
    pub const MSVCRT10_DLL: &'static str =
        "https://www.dllme.com/dll/files/msvcrt10/319a06344cb5287f0f917add74a6e177";

    /// WineHQ for running 32-bit Windows apps on Linux
    pub const WINEHQ: &'static str = "https://www.winehq.org/";
}

/// Show the Filter Factory missing dependencies dialog
pub fn show_filter_factory_warning(ui: &mut egui::Ui) -> bool {
    let status = filter_factory_status();

    if matches!(status, FilterFactoryStatus::Available) {
        return true; // Available, no warning needed
    }

    let mut continue_anyway = false;

    egui::Window::new("⚠ Windows 8BF Runtime Required")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ui.ctx(), |ui| {
            ui.set_min_width(400.0);
            ui.set_max_width(500.0);
            ui.vertical(|ui| {
                ui.add_space(10.0);
                ui.heading("⚠ Windows 8BF Dependencies Missing");
                ui.add_space(5.0);
                ui.label(filter_factory_status_message());
                ui.add_space(10.0);

                ui.separator();
                ui.add_space(5.0);

                ui.label("FreeView's native libfv_plugin_runtime.so supports plugins compiled natively for Linux.");
                ui.label("It cannot execute existing Windows .8bf binaries; those still require Wine and the Windows runtime DLLs.");
                ui.add_space(10.0);
                ui.label("To run this Windows Filter Factory plugin, install the missing components:");
                ui.add_space(5.0);

                // List missing components with download links
                ui.vertical(|ui| {
                    ui.label("Required components:");
                    ui.add_space(5.0);

                    if !is_plugin_dll_32_available() || !is_plugin_dll_64_available() {
                        ui.horizontal(|ui| {
                            ui.label("• PLUGIN.dll (Filter Factory runtime)");
                            if ui.small_button("⚠ dllme.com (unofficial)").clicked() {
                                open_url(FilterFactoryDownloadUrls::PLUGIN_DLL);
                            }
                        });
                    }

                    if !is_msvcrt10_available() {
                        ui.horizontal(|ui| {
                            ui.label("• MSVCRT10.dll (Visual C++ 1.0 runtime, 32-bit only)");
                            if ui.small_button("⚠ dllme.com (unofficial)").clicked() {
                                open_url(FilterFactoryDownloadUrls::MSVCRT10_DLL);
                            }
                        });
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                // Installation instructions
                ui.vertical(|ui| {
                    ui.label("📁 Installation Instructions:");
                    ui.add_space(5.0);
                    ui.label("1. Download the DLLs using the links above");
                    ui.label("2. Extract/unzip the downloaded files");
                    ui.label("3. Place the DLLs in one of these locations (searched at startup):");
                    for path in get_install_locations_display() {
                        ui.label(format!("   • {}", path));
                    }
                    ui.label("4. Restart FreeView");
                    ui.add_space(5.0);
                    ui.hyperlink_to(
                        "Wine is required on Linux/Unix to run existing Windows .8bf plugins.",
                        FilterFactoryDownloadUrls::WINEHQ,
                    );
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                ui.label("Options:");
                ui.add_space(5.0);

                ui.horizontal(|ui| {
                    if ui.add_sized([120.0, 30.0], egui::Button::new("✓ Continue Anyway")).clicked() {
                        continue_anyway = true;
                    }

                    if ui.add_sized([150.0, 30.0], egui::Button::new("🔗 Adobe SDK (official)")).clicked() {
                        open_url(FilterFactoryDownloadUrls::ADOBE_FILTER_FACTORY_SDK);
                    }

                    if ui.add_sized([150.0, 30.0], egui::Button::new("⚠ dllme.com PLUGIN.dll")).clicked() {
                        open_url(FilterFactoryDownloadUrls::PLUGIN_DLL);
                    }

                    if ui.add_sized([150.0, 30.0], egui::Button::new("⚠ dllme.com pspiHost.dll")).clicked() {
                        open_url(FilterFactoryDownloadUrls::PSPI_HOST_DLL);
                    }

                    if ui.add_sized([150.0, 30.0], egui::Button::new("⚠ dllme.com MSVCRT10.dll")).clicked() {
                        open_url(FilterFactoryDownloadUrls::MSVCRT10_DLL);
                    }

                    if ui.add_sized([120.0, 30.0], egui::Button::new("🔗 Microsoft VC++")).clicked() {
                        open_url(FilterFactoryDownloadUrls::MICROSOFT_VC_REDIST);
                    }

                    if ui.add_sized([100.0, 30.0], egui::Button::new("✗ Cancel")).clicked() {
                        // User cancelled - do nothing
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(5.0);
                ui.small("⚠ LEGAL WARNING: dllme.com is an unofficial third-party site.");
                ui.small("Downloading DLLs carries risks (malware, version mismatch, license).");
                ui.small("YOU ASSUME ALL RESPONSIBILITY. FreeView developers not liable.");
                ui.small("Prefer official sources (Adobe SDK, Microsoft) when possible.");
            });
        });

    continue_anyway
}

/// Get enablement state for Filter Factory menu items
pub fn filter_factory_enabled() -> bool {
    is_filter_factory_available()
}

pub fn is_plugin_dll_32_available() -> bool {
    matches!(filter_factory_status(), FilterFactoryStatus::Available)
        || matches!(
            filter_factory_status(),
            FilterFactoryStatus::MissingMultiple {
                plugin_dll_32: false,
                ..
            }
        )
}

pub fn is_plugin_dll_64_available() -> bool {
    matches!(filter_factory_status(), FilterFactoryStatus::Available)
        || matches!(
            filter_factory_status(),
            FilterFactoryStatus::MissingMultiple {
                plugin_dll_64: false,
                ..
            }
        )
}

pub fn is_msvcrt10_available() -> bool {
    matches!(filter_factory_status(), FilterFactoryStatus::Available)
        || matches!(
            filter_factory_status(),
            FilterFactoryStatus::MissingMultiple {
                msvcrt10: false,
                ..
            }
        )
}

pub fn open_url(url: &str) {
    #[cfg(target_os = "linux")]
    {
        let _ = StdCommand::new("xdg-open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = StdCommand::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = StdCommand::new("open").arg(url).spawn();
    }
}
