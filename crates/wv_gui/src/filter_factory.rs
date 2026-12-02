use eframe::egui;
use crate::Command;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Result of checking Filter Factory dependencies
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterFactoryStatus {
    /// All dependencies found and working
    Available,
    /// Missing PLUGIN.dll (Filter Factory runtime)
    MissingPluginDll { path32: Option<PathBuf>, path64: Option<PathBuf> },
    /// Missing MSVCRT10.dll (Visual C++ 1.0 runtime, 32-bit only)
    MissingMsvcrt10 { path32: Option<PathBuf> },
    /// Multiple missing dependencies
    MissingMultiple {
        plugin_dll_32: bool,
        plugin_dll_64: bool,
        msvcrt10: bool,
    },
}

static FILTER_FACTORY_STATUS: OnceLock<FilterFactoryStatus> = OnceLock::new();

/// Known paths where Filter Factory DLLs might be installed
/// Known DLL names for Filter Factory (public for 8BF filter)
pub const PLUGIN_DLL_NAMES: &[&str] = &["PLUGIN.dll", "plugin.dll"];
const MSVCRT10_NAMES: &[&str] = &["MSVCRT10.dll", "msvcrt10.dll"];

/// Search paths for Filter Factory DLLs (public for 8BF filter)
pub fn search_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    
    // Current directory
    paths.push(std::env::current_dir().unwrap_or_default());
    
    // IrfanView / WingoView installation directories
    if let Ok(program_files) = std::env::var("ProgramFiles") {
        let pf = PathBuf::from(program_files);
        paths.push(pf.join("IrfanView"));
        paths.push(pf.join("IrfanView").join("Plugins"));
        paths.push(pf.join("IrfanView").join("Plugins32"));
        paths.push(pf.join("IrfanView").join("Plugins").join("Filter Factory 8BF"));
        paths.push(pf.join("IrfanView").join("Plugins32").join("Filter Factory 8BF"));
        paths.push(pf.join("WingoView"));
        paths.push(pf.join("WingoView").join("Plugins"));
        paths.push(pf.join("WingoView").join("Plugins32"));
    }
    
    if let Ok(program_files_x86) = std::env::var("ProgramFiles(x86)") {
        let pf = PathBuf::from(program_files_x86);
        paths.push(pf.join("IrfanView"));
        paths.push(pf.join("IrfanView").join("Plugins"));
        paths.push(pf.join("IrfanView").join("Plugins32"));
        paths.push(pf.join("IrfanView").join("Plugins").join("Filter Factory 8BF"));
        paths.push(pf.join("IrfanView").join("Plugins32").join("Filter Factory 8BF"));
        paths.push(pf.join("WingoView"));
        paths.push(pf.join("WingoView").join("Plugins"));
        paths.push(pf.join("WingoView").join("Plugins32"));
    }
    
    // Wine prefix
    if let Ok(wine_prefix) = std::env::var("WINEPREFIX") {
        paths.push(PathBuf::from(&wine_prefix).join("drive_c").join("Program Files").join("IrfanView"));
        paths.push(PathBuf::from(&wine_prefix).join("drive_c").join("Program Files").join("IrfanView").join("Plugins"));
        paths.push(PathBuf::from(&wine_prefix).join("drive_c").join("Program Files").join("IrfanView").join("Plugins32"));
        paths.push(PathBuf::from(&wine_prefix).join("drive_c").join("Program Files").join("WingoView"));
        paths.push(PathBuf::from(&wine_prefix).join("drive_c").join("Program Files").join("WingoView").join("Plugins"));
        paths.push(PathBuf::from(&wine_prefix).join("drive_c").join("Program Files").join("WingoView").join("Plugins32"));
    }
    
    // System directories
    if let Ok(windir) = std::env::var("WINDIR") {
        paths.push(PathBuf::from(&windir).join("System32"));
        paths.push(PathBuf::from(&windir).join("SysWOW64"));
    }
    
    paths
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
                // Heuristic: check if 32-bit or 64-bit by checking architecture
                // For simplicity, we'll check both Program Files locations
                if path.to_string_lossy().contains("Program Files (x86)") || 
                   path.to_string_lossy().contains("Plugins32") ||
                   path.to_string_lossy().contains("SysWOW64") {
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
        FilterFactoryStatus::MissingMsvcrt10 { .. } => {
            "Visual C++ 1.0 runtime (MSVCRT10.dll) not found".to_string()
        }
        FilterFactoryStatus::MissingMultiple { plugin_dll_32, plugin_dll_64, msvcrt10 } => {
            let mut parts = Vec::new();
            if *plugin_dll_32 { parts.push("PLUGIN.dll (32-bit)"); }
            if *plugin_dll_64 { parts.push("PLUGIN.dll (64-bit)"); }
            if *msvcrt10 { parts.push("MSVCRT10.dll (Visual C++ 1.0 runtime)"); }
            format!("Missing Filter Factory dependencies: {}", parts.join(", "))
        }
    }
}

/// Official download URLs for legitimate sources
pub struct FilterFactoryDownloadUrls;

impl FilterFactoryDownloadUrls {
    /// Microsoft's official Visual C++ Redistributables page
    /// MSVCRT10.dll is from Visual C++ 1.0 (1993) - may not be available from Microsoft anymore
    pub const MICROSOFT_VC_REDIST: &'static str = "https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist";
    
    /// Microsoft's legacy Visual C++ runtimes (archived)
    pub const MICROSOFT_LEGACY_VC: &'static str = "https://www.microsoft.com/en-us/download/details.aspx?id=26368";
    
    /// Adobe's Filter Factory SDK (official source for PLUGIN.dll)
    pub const ADOBE_FILTER_FACTORY_SDK: &'static str = "https://developer.adobe.com/photoshop/sdk.html";
    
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
    
    egui::Window::new("⚠ Filter Factory Unavailable")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ui.ctx(), |ui| {
            ui.set_min_width(500.0);
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                ui.heading("⚠ Filter Factory Plugins Unavailable");
                ui.add_space(10.0);
                ui.label(filter_factory_status_message());
                ui.add_space(15.0);
                
                ui.separator();
                ui.add_space(5.0);
                
                ui.label("Filter Factory plugins require additional runtime components that are not installed:");
                ui.add_space(5.0);
                
                // List missing components with official download links
                ui.vertical(|ui| {
                    ui.label("Required components:");
                    ui.add_space(5.0);
                    
                    if !is_plugin_dll_32_available() || !is_plugin_dll_64_available() {
                        ui.horizontal(|ui| {
                            ui.label("• PLUGIN.dll (Filter Factory runtime)");
                            if ui.small_button("ℹ Adobe Filter Factory SDK").clicked() {
                                open_url(FilterFactoryDownloadUrls::ADOBE_FILTER_FACTORY_SDK);
                            }
                        });
                    }
                    
                    if !is_msvcrt10_available() {
                        ui.horizontal(|ui| {
                            ui.label("• MSVCRT10.dll (Visual C++ 1.0 runtime, 32-bit only)");
                            if ui.small_button("ℹ Microsoft VC++ Redistributables").clicked() {
                                open_url(FilterFactoryDownloadUrls::MICROSOFT_VC_REDIST);
                            }
                            if ui.small_button("ℹ Legacy VC++ Runtimes").clicked() {
                                open_url(FilterFactoryDownloadUrls::MICROSOFT_LEGACY_VC);
                            }
                        });
                    }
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
                    
                    if ui.add_sized([120.0, 30.0], egui::Button::new("🔗 Open Adobe SDK Page")).clicked() {
                        open_url(FilterFactoryDownloadUrls::ADOBE_FILTER_FACTORY_SDK);
                    }
                    
                    if ui.add_sized([120.0, 30.0], egui::Button::new("🔗 Microsoft VC++ Runtimes")).clicked() {
                        open_url(FilterFactoryDownloadUrls::MICROSOFT_VC_REDIST);
                    }
                    
                    if ui.add_sized([120.0, 30.0], egui::Button::new("✗ Cancel")).clicked() {
                        // User cancelled - do nothing
                    }
                });
                
                ui.add_space(10.0);
                ui.small("Note: Filter Factory plugins are legacy 32-bit Adobe plugins from the 1990s.");
                ui.small("They require legacy runtimes that are no longer distributed by Microsoft/Adobe.");
                ui.small("Consider using native Rust effects instead (Blur, Sharpen, Sepia, etc.).");
            });
        });
    
    continue_anyway
}

fn is_plugin_dll_32_available() -> bool {
    // Simplified check - in reality this would check the cached status
    matches!(filter_factory_status(), FilterFactoryStatus::Available) || 
    matches!(filter_factory_status(), FilterFactoryStatus::MissingMultiple { plugin_dll_32: false, .. })
}

fn is_plugin_dll_64_available() -> bool {
    matches!(filter_factory_status(), FilterFactoryStatus::Available) || 
    matches!(filter_factory_status(), FilterFactoryStatus::MissingMultiple { plugin_dll_64: false, .. })
}

fn is_msvcrt10_available() -> bool {
    matches!(filter_factory_status(), FilterFactoryStatus::Available) || 
    matches!(filter_factory_status(), FilterFactoryStatus::MissingMultiple { msvcrt10: false, .. })
}

fn open_url(url: &str) {
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
}

/// Check if Filter Factory should be shown in menus
pub fn should_show_filter_factory() -> bool {
    // Always show the menu item, but disable if unavailable
    true
}

/// Get enablement state for Filter Factory menu items
pub fn filter_factory_enabled() -> bool {
    is_filter_factory_available()
}

/// Wrapper for Filter Factory menu button
pub fn filter_factory_menu_button(ui: &mut egui::Ui, has_image: bool) -> Option<Command> {
    let enabled = has_image && filter_factory_enabled();
    let mut action = None;
    
    if ui
        .add_enabled(enabled, egui::Button::new("Photoshop 8BF Filter..."))
        .clicked()
    {
        if !filter_factory_enabled() {
            // Show warning but don't execute
            return None;
        }
        // This will be handled by the main command system
        action = Some(Command::EightBfFilter);
    }
    
    action
}