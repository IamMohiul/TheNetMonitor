//! Per-user app settings (%APPDATA%\TheNetMonitor\ui.json) and Windows auto-start.

use std::path::PathBuf;

use netmon_core::fsutil::{read_json_or_default, user_config_dir, write_json};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GraphStyle {
    /// Numbers only.
    Text,
    #[default]
    Area,
    Bars,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UiSettings {
    pub widget_enabled: bool,
    /// Let mouse clicks pass through the widget to what is underneath.
    pub click_through: bool,
    /// Background opacity of the widget, 0–100.
    pub opacity: u8,
    pub widget_graph: GraphStyle,
    /// Separate graphs for download and upload instead of one combined graph.
    pub widget_split: bool,
    pub font_size: f32,
    /// Top-left corner in screen pixels after the user dragged the widget;
    /// `None` keeps it next to the clock.
    pub custom_position: Option<(i32, i32)>,
    pub hide_on_fullscreen: bool,
    /// Show speeds in bits (Mb/s) instead of bytes (MB/s).
    pub bits: bool,
    pub chart_style: GraphStyle,
    pub chart_split: bool,
    pub down_color: String,
    pub up_color: String,
    /// "system", "light" or "dark".
    pub theme: String,
    pub autostart: bool,
    /// Plan alerts already shown as notifications ("<period start>:<kind>").
    pub notified: Vec<String>,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            widget_enabled: true,
            click_through: false,
            opacity: 70,
            widget_graph: GraphStyle::Area,
            widget_split: false,
            font_size: 11.5,
            custom_position: None,
            hide_on_fullscreen: true,
            bits: false,
            chart_style: GraphStyle::Area,
            chart_split: false,
            down_color: "#3b9cff".into(),
            up_color: "#ff9f43".into(),
            theme: "system".into(),
            autostart: true,
            notified: Vec::new(),
        }
    }
}

fn path() -> PathBuf {
    user_config_dir().join("ui.json")
}

pub fn load() -> UiSettings {
    let mut s: UiSettings = read_json_or_default(&path());
    s.opacity = s.opacity.min(100);
    s.font_size = s.font_size.clamp(8.0, 20.0);
    s
}

pub fn save(s: &UiSettings) {
    if let Err(e) = write_json(&path(), s) {
        eprintln!("could not save settings: {e}");
    }
}

// ---------------------------------------------------------------------------
// Auto-start: HKCU\...\Run. The app never needs administrator rights, so
// Windows always runs it at sign-in (the capture service starts on its own).
// ---------------------------------------------------------------------------

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "TheNetMonitor";

fn run_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --autostart", exe.display()))
}

/// Makes the Run entry match the setting and the current program path.
/// Called at every start, so moving or updating the program never breaks it.
pub fn sync_autostart(enabled: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE)
        .map_err(|e| format!("could not open the Run key: {e}"))?;
    if enabled {
        let want = run_command().ok_or("could not find the program path")?;
        let have: Option<String> = key.get_value(RUN_VALUE).ok();
        if have.as_deref().map(|h| !h.eq_ignore_ascii_case(&want)).unwrap_or(true) {
            key.set_value(RUN_VALUE, &want).map_err(|e| format!("could not set auto-start: {e}"))?;
        }
    } else {
        match key.delete_value(RUN_VALUE) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("could not remove auto-start: {e}")),
        }
    }
    Ok(())
}

/// Reads the taskbar theme (light or dark) from the Windows settings.
pub fn taskbar_is_light() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("SystemUsesLightTheme"))
        .map(|v| v != 0)
        .unwrap_or(false)
}

pub fn parse_color(hex: &str) -> (f32, f32, f32) {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let Ok(v) = u32::from_str_radix(h, 16) {
            return (
                ((v >> 16) & 0xff) as f32 / 255.0,
                ((v >> 8) & 0xff) as f32 / 255.0,
                (v & 0xff) as f32 / 255.0,
            );
        }
    }
    (0.23, 0.61, 1.0)
}
