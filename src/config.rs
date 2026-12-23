//! Settings load/save (settings.json) and color scheme types.

use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

pub const ZOOM_LEVELS: &[f32] = &[
    0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0,
];
pub const ZOOM_DEFAULT_INDEX: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchAction {
    Tab,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorShape {
    Block,
    IBeam,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorBlink {
    System,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollbarVisibility {
    System,
    Always,
    Never,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub palette: String,
    pub color_scheme: ColorScheme,
    pub launch_action: LaunchAction,
    pub window_folders: u8,
    pub tab_folders: u8,
    pub prompt_folders: u8,
    pub highlight_running: bool,
    pub show_agent_footer: bool,
    pub show_skills_sidebar: bool,
    pub highlight_sessions: bool,
    pub use_system_font: bool,
    pub font_family: String,
    pub font_size: f32,
    pub line_spacing: f32,
    pub column_spacing: f32,
    pub bold_is_bright: bool,
    pub cursor_shape: CursorShape,
    pub cursor_blink: CursorBlink,
    pub default_columns: u16,
    pub default_rows: u16,
    pub zoom: f32,
    pub scrollbars: ScrollbarVisibility,
    pub scroll_on_keystroke: bool,
    pub copy_on_select: bool,
    pub scroll_on_output: bool,
    pub limit_scrollback: bool,
    pub scrollback_lines: usize,
    pub visual_bell: bool,
    pub shell: String,
    pub startup_command: String,
    pub search_match_case: bool,
    pub search_whole_words: bool,
    pub search_regex: bool,
    pub search_wrap: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            palette: "iTerm2".to_string(),
            color_scheme: ColorScheme::Dark,
            launch_action: LaunchAction::Window,
            window_folders: 1,
            tab_folders: 1,
            prompt_folders: 3,
            highlight_running: true,
            show_agent_footer: true,
            show_skills_sidebar: false,
            highlight_sessions: true,
            use_system_font: false,
            font_family: default_monospace_family().to_string(),
            font_size: if cfg!(target_os = "linux") {
                default_font_size()
            } else {
                12.0
            },
            line_spacing: 1.0,
            column_spacing: 1.0,
            bold_is_bright: true,
            cursor_shape: CursorShape::Block,
            cursor_blink: CursorBlink::Off,
            default_columns: 96,
            default_rows: 28,
            zoom: 1.0,
            scrollbars: ScrollbarVisibility::System,
            scroll_on_keystroke: true,
            copy_on_select: true,
            scroll_on_output: false,
            limit_scrollback: false,
            scrollback_lines: 10_000,
            visual_bell: true,
            shell: String::new(),
            startup_command: String::new(),
            search_match_case: false,
            search_whole_words: false,
            search_regex: false,
            search_wrap: true,
        }
    }
}

impl Settings {
    #[cfg(not(test))]
    pub fn load() -> Self {
        let path = settings_file();
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        Self::from_json(&raw)
    }

    fn from_json(raw: &str) -> Self {
        let mut settings: Self = serde_json::from_str(raw).unwrap_or_default();
        settings.migrate_generic_font();
        settings.clamp();
        settings
    }

    fn migrate_generic_font(&mut self) {
        if !cfg!(target_os = "linux") || !self.font_family.trim().eq_ignore_ascii_case("monospace")
        {
            return;
        }
        self.font_family = default_monospace_family().to_string();
        if self.font_size == 12.0 {
            self.font_size = default_font_size();
        }
    }

    #[cfg(test)]
    pub fn load() -> Self {
        let _ = settings_file();
        Self::default()
    }

    #[cfg(not(test))]
    pub fn save(&self) {
        let mut copy = self.clone();
        copy.clamp();
        let _ = atomic_write_json(&settings_file(), &copy);
    }

    #[cfg(test)]
    pub fn save(&self) {}

    pub fn clamp(&mut self) {
        self.window_folders = self.window_folders.min(3);
        self.tab_folders = self.tab_folders.min(3);
        self.prompt_folders = self.prompt_folders.min(3);
        self.font_size = self.font_size.clamp(6.0, 48.0);
        self.line_spacing = self.line_spacing.clamp(1.0, 2.0);
        self.column_spacing = self.column_spacing.clamp(1.0, 2.0);
        self.default_columns = self.default_columns.clamp(20, 400);
        self.default_rows = self.default_rows.clamp(5, 200);
        self.zoom = self.zoom.clamp(0.5, 4.0);
        self.scrollback_lines = self.scrollback_lines.min(1_000_000);
    }

    pub fn effective_font_family(&self) -> &str {
        if self.use_system_font || self.font_family.trim().is_empty() {
            default_monospace_family()
        } else {
            self.font_family.trim()
        }
    }

    pub fn effective_font_size(&self) -> f32 {
        let base = if self.use_system_font {
            default_font_size()
        } else {
            self.font_size
        };
        (base * self.zoom).clamp(5.0, 96.0)
    }

    pub fn next_zoom(&self, step: i32) -> f32 {
        if step == 0 {
            return ZOOM_LEVELS[ZOOM_DEFAULT_INDEX];
        }
        let nearest = ZOOM_LEVELS
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                (*a - self.zoom)
                    .abs()
                    .partial_cmp(&(*b - self.zoom).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(idx, _)| idx)
            .unwrap_or(ZOOM_DEFAULT_INDEX);
        let next = (nearest as i32 + step).clamp(0, (ZOOM_LEVELS.len() - 1) as i32) as usize;
        ZOOM_LEVELS[next]
    }
}

pub fn default_monospace_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Monaco"
    } else if cfg!(target_os = "windows") {
        "Consolas"
    } else if cfg!(target_os = "linux") {
        crate::fonts::TERMINAL_FAMILY
    } else {
        "Monospace"
    }
}

pub fn default_font_size() -> f32 {
    if cfg!(target_os = "macos") {
        12.0
    } else if cfg!(target_os = "linux") {
        13.0
    } else {
        11.0
    }
}

pub fn project_dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("org", "x", "velocitty")
}

pub fn config_dir() -> PathBuf {
    project_dirs()
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| home_dir().join(".config").join("velocitty"))
}

pub fn data_dir() -> PathBuf {
    project_dirs()
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| home_dir().join(".local").join("share").join("velocitty"))
}

pub fn state_dir() -> PathBuf {
    project_dirs()
        .and_then(|d| d.state_dir().map(Path::to_path_buf))
        .unwrap_or_else(|| {
            if cfg!(target_os = "linux") {
                home_dir().join(".local").join("state").join("velocitty")
            } else {
                data_dir()
            }
        })
}

pub fn settings_file() -> PathBuf {
    config_dir().join("settings.json")
}

pub fn home_dir() -> PathBuf {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Atomically serialize JSON to `path` via a sibling `.tmp` file so crashes never truncate config/state.
pub fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_stepping_matches_velocitty_levels() {
        let mut s = Settings::default();
        assert_eq!(s.next_zoom(1), 1.1);
        s.zoom = 1.1;
        assert_eq!(s.next_zoom(1), 1.25);
        assert_eq!(s.next_zoom(0), 1.0);
        assert_eq!(s.next_zoom(-1), 1.0);
    }

    #[test]
    fn clamp_keeps_ranges_valid() {
        let mut s = Settings {
            window_folders: 9,
            default_columns: 2,
            default_rows: 999,
            line_spacing: 5.0,
            ..Settings::default()
        };
        s.clamp();
        assert_eq!(s.window_folders, 3);
        assert_eq!(s.default_columns, 20);
        assert_eq!(s.default_rows, 200);
        assert_eq!(s.line_spacing, 2.0);
    }

    #[test]
    fn defaults_per_platform() {
        let s = Settings::default();
        assert!(!s.use_system_font);
        assert_eq!(s.palette, "iTerm2");
        assert_eq!(s.cursor_blink, CursorBlink::Off);
        let size = if cfg!(target_os = "linux") {
            13.0
        } else {
            12.0
        };
        assert_eq!(s.font_size, size);
        assert_eq!(s.effective_font_size(), size);
        if cfg!(target_os = "macos") {
            assert_eq!(s.font_family, "Monaco");
        }
        if cfg!(target_os = "linux") {
            assert_eq!(s.font_family, "Geist Mono");
        }
    }

    fn loaded_font(raw: &str) -> (String, f32) {
        let s = Settings::from_json(raw);
        (s.font_family, s.font_size)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn generic_font_is_migrated() {
        assert_eq!(
            loaded_font(r#"{"font_family":"Monospace","font_size":12.0}"#),
            ("Geist Mono".to_string(), 13.0)
        );
        assert_eq!(
            loaded_font(r#"{"font_family":"monospace","font_size":16.0}"#),
            ("Geist Mono".to_string(), 16.0)
        );
    }

    #[test]
    fn custom_font_is_untouched() {
        assert_eq!(
            loaded_font(r#"{"font_family":"Hack","font_size":12.0}"#),
            ("Hack".to_string(), 12.0)
        );
        assert_eq!(
            loaded_font(r#"{"font_family":"Noto Sans Mono","font_size":10.5}"#),
            ("Noto Sans Mono".to_string(), 10.5)
        );
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn generic_font_is_kept() {
        assert_eq!(
            loaded_font(r#"{"font_family":"Monospace","font_size":12.0}"#),
            ("Monospace".to_string(), 12.0)
        );
    }
}
