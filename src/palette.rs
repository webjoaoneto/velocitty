//! Color palettes and custom color handling.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;

use gpui::{Hsla, Rgba, rgb};

use crate::config::{ColorScheme, data_dir};

pub const DEFAULT_PALETTE: &str = "iTerm2";
const LIGHT_TEXT: [u8; 3] = [0xff, 0xff, 0xff];
const DARK_TEXT: [u8; 3] = [0x1e, 0x1e, 0x1e];
const MIN_TEXT_CONTRAST: f64 = 4.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CustomColor {
    Blue,
    Turquoise,
    Teal,
    Green,
    Red,
    Purple,
    Pink,
    Orange,
    Yellow,
}

impl CustomColor {
    pub const ALL: [Self; 9] = [
        Self::Blue,
        Self::Turquoise,
        Self::Teal,
        Self::Green,
        Self::Red,
        Self::Purple,
        Self::Pink,
        Self::Orange,
        Self::Yellow,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Turquoise => "turquoise",
            Self::Teal => "teal",
            Self::Green => "green",
            Self::Red => "red",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
        }
    }

    pub fn key_name(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Turquoise => "Turquoise",
            Self::Teal => "Teal",
            Self::Green => "Green",
            Self::Red => "Red",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "blue" => Some(Self::Blue),
            "turquoise" => Some(Self::Turquoise),
            "teal" => Some(Self::Teal),
            "green" => Some(Self::Green),
            "red" => Some(Self::Red),
            "purple" => Some(Self::Purple),
            "pink" => Some(Self::Pink),
            "orange" => Some(Self::Orange),
            "yellow" => Some(Self::Yellow),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn to_hsla(self) -> Hsla {
        let packed = ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32);
        rgb(packed).into()
    }

    pub fn to_rgba(self, alpha: f32) -> Hsla {
        let mut c: Rgba = rgb(((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32));
        c.a = alpha;
        c.into()
    }

    pub fn mix(self, other: Self, self_weight: f32) -> Self {
        let w = self_weight.clamp(0.0, 1.0);
        let o = 1.0 - w;
        Self {
            r: (self.r as f32 * w + other.r as f32 * o).round() as u8,
            g: (self.g as f32 * w + other.g as f32 * o).round() as u8,
            b: (self.b as f32 * w + other.b as f32 * o).round() as u8,
        }
    }

    pub fn dimmed(self) -> Self {
        Self {
            r: (self.r as f32 * 0.66).round() as u8,
            g: (self.g as f32 * 0.66).round() as u8,
            b: (self.b as f32 * 0.66).round() as u8,
        }
    }

    pub fn parse_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#')?;
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }
}

#[derive(Debug, Clone)]
pub struct PaletteScheme {
    pub background: RgbColor,
    pub foreground: RgbColor,
    pub titlebar: RgbColor,
    pub titlebar_text: RgbColor,
    pub overview_bg: RgbColor,
    pub remote: RgbColor,
    pub remote_text: RgbColor,
    pub admin: RgbColor,
    pub admin_text: RgbColor,
    pub is_dark: bool,
    pub ansi: [RgbColor; 16],
    pub custom: [(CustomColor, RgbColor, RgbColor); 9],
}

impl PaletteScheme {
    pub fn custom_color(&self, color: CustomColor) -> (RgbColor, RgbColor) {
        self.custom
            .iter()
            .find(|(c, _, _)| *c == color)
            .map(|(_, bg, fg)| (*bg, *fg))
            .unwrap_or((self.remote, self.remote_text))
    }

    /// Translucent wash laid over the titlebar/tab when a command is running or the visual bell fires.
    pub fn active_wash(&self) -> Hsla {
        if self.is_dark {
            RgbColor::new(255, 255, 255).to_rgba(0.16)
        } else {
            RgbColor::new(0, 0, 0).to_rgba(0.10)
        }
    }

    /// Resolves an xterm 256-color palette index (`0..=255`) to RGB.
    pub fn indexed_rgb(&self, idx: u8) -> RgbColor {
        if idx < 16 {
            return self.ansi[idx as usize];
        }
        if idx < 232 {
            let n = idx - 16;
            let r = n / 36;
            let g = (n % 36) / 6;
            let b = n % 6;
            let to_u8 = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            return RgbColor::new(to_u8(r), to_u8(g), to_u8(b));
        }
        let gray = 8 + (idx - 232) * 10;
        RgbColor::new(gray, gray, gray)
    }

    /// Resolves an `alacritty_terminal` color table index for OSC 4/10/11/12 queries.
    pub fn color_for_index(&self, index: usize) -> Option<RgbColor> {
        match index {
            0..=255 => Some(self.indexed_rgb(index as u8)),
            256 | 258 | 267 => Some(self.foreground),
            257 => Some(self.background),
            259..=266 => Some(self.ansi[index - 259].dimmed()),
            268 => Some(self.background.dimmed()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Palette {
    pub id: String,
    pub display_name: String,
    pub light: PaletteScheme,
    pub dark: PaletteScheme,
}

impl Palette {
    pub fn variant(&self, scheme: ColorScheme, system_is_dark: bool) -> &PaletteScheme {
        let dark = match scheme {
            ColorScheme::Dark => true,
            ColorScheme::Light => false,
            ColorScheme::System => system_is_dark,
        };
        if dark { &self.dark } else { &self.light }
    }
}

const BUILTIN_PALETTES: &[(&str, &str)] = &[
    (
        "01-Amber",
        include_str!("../data/palettes/01-Amber.palette"),
    ),
    ("01-Cyan", include_str!("../data/palettes/01-Cyan.palette")),
    (
        "01-Green",
        include_str!("../data/palettes/01-Green.palette"),
    ),
    ("01-Red", include_str!("../data/palettes/01-Red.palette")),
    (
        "01-White",
        include_str!("../data/palettes/01-White.palette"),
    ),
    (
        "01-Yellow",
        include_str!("../data/palettes/01-Yellow.palette"),
    ),
    (
        "Afterglow",
        include_str!("../data/palettes/Afterglow.palette"),
    ),
    (
        "Catppuccin Mocha",
        include_str!("../data/palettes/Catppuccin Mocha.palette"),
    ),
    ("Elio", include_str!("../data/palettes/Elio.palette")),
    (
        "Espresso",
        include_str!("../data/palettes/Espresso.palette"),
    ),
    ("iTerm2", include_str!("../data/palettes/iTerm2.palette")),
    ("Mint", include_str!("../data/palettes/Mint.palette")),
    ("Monokai", include_str!("../data/palettes/Monokai.palette")),
    ("Morada", include_str!("../data/palettes/Morada.palette")),
    ("nord", include_str!("../data/palettes/nord.palette")),
    (
        "solarized",
        include_str!("../data/palettes/solarized.palette"),
    ),
];

pub fn palette_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![data_dir().join("palettes")];
    if let Some(home) = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()) {
        dirs.push(home.join(".local/share/velocitty/palettes"));
    }
    #[cfg(target_os = "linux")]
    dirs.push(PathBuf::from("/usr/share/velocitty/palettes"));
    dirs
}

pub fn load_all_palettes() -> Vec<Palette> {
    let mut by_id: BTreeMap<String, Palette> = BTreeMap::new();
    for (id, raw) in BUILTIN_PALETTES {
        if let Ok(palette) = parse_palette(id, raw) {
            by_id.insert((*id).to_string(), palette);
        }
    }
    for dir in palette_dirs().into_iter().rev() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("palette") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(palette) = parse_palette(stem, &raw)
            {
                by_id.insert(stem.to_string(), palette);
            }
        }
    }
    let mut palettes: Vec<Palette> = by_id.into_values().collect();
    palettes.sort_by_key(|p| p.display_name.to_ascii_lowercase());
    palettes
}

pub fn resolve_palette<'a>(palettes: &'a [Palette], name: &str) -> &'a Palette {
    palettes
        .iter()
        .find(|p| p.id == name)
        .or_else(|| palettes.iter().find(|p| p.id == DEFAULT_PALETTE))
        .unwrap_or(&palettes[0])
}

pub fn parse_palette(id: &str, raw: &str) -> Result<Palette, String> {
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut current_section = String::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current_section = sec.trim().to_string();
            sections.entry(current_section.clone()).or_default();
            continue;
        }
        if let Some((key, val)) = trimmed.split_once('=') {
            sections
                .entry(current_section.clone())
                .or_default()
                .insert(key.trim().to_string(), val.trim().to_string());
        }
    }

    let palette_sec = sections.get("Palette");
    let display_name = palette_sec
        .and_then(|m| m.get("Name"))
        .cloned()
        .unwrap_or_else(|| id.to_string());

    let light_map = sections
        .get("Light")
        .or(palette_sec)
        .ok_or_else(|| format!("palette {id} missing [Light] or [Palette]"))?;
    let dark_map = sections
        .get("Dark")
        .or(palette_sec)
        .ok_or_else(|| format!("palette {id} missing [Dark] or [Palette]"))?;

    Ok(Palette {
        id: id.to_string(),
        display_name,
        light: build_scheme(light_map)?,
        dark: build_scheme(dark_map)?,
    })
}

fn build_scheme(map: &HashMap<String, String>) -> Result<PaletteScheme, String> {
    let color = |key: &str| -> Result<RgbColor, String> {
        let val = map
            .get(key)
            .ok_or_else(|| format!("missing palette key {key}"))?;
        RgbColor::parse_hex(val).ok_or_else(|| format!("invalid hex color for {key}: {val}"))
    };

    let background = color("Background")?;
    let foreground = color("Foreground")?;
    let titlebar = color("Titlebar")?;
    let titlebar_text = if contrast(titlebar, foreground) >= MIN_TEXT_CONTRAST {
        foreground
    } else {
        readable_text(titlebar)
    };
    let remote = color("Remote")?;
    let admin = color("Admin")?;
    let remote_text = readable_text(remote);
    let admin_text = readable_text(admin);
    let overview_bg = background.mix(foreground, 0.90);

    let mut ansi = [RgbColor::new(0, 0, 0); 16];
    for (i, slot) in ansi.iter_mut().enumerate() {
        *slot = color(&format!("Color{}", i + 1))?;
    }

    let mut custom = [(
        CustomColor::Blue,
        RgbColor::new(0, 0, 0),
        RgbColor::new(255, 255, 255),
    ); 9];
    for (idx, c) in CustomColor::ALL.iter().enumerate() {
        let bg = color(c.key_name())?;
        custom[idx] = (*c, bg, readable_text(bg));
    }

    Ok(PaletteScheme {
        background,
        foreground,
        titlebar,
        titlebar_text,
        overview_bg,
        remote,
        remote_text,
        admin,
        admin_text,
        is_dark: luminance(background) < 0.179,
        ansi,
        custom,
    })
}

fn luminance(color: RgbColor) -> f64 {
    fn linear(ch: u8) -> f64 {
        let c = ch as f64 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn contrast(a: RgbColor, b: RgbColor) -> f64 {
    let la = luminance(a);
    let lb = luminance(b);
    let (lighter, darker) = if la >= lb { (la, lb) } else { (lb, la) };
    (lighter + 0.05) / (darker + 0.05)
}

pub fn readable_text(bg: RgbColor) -> RgbColor {
    let light = RgbColor::new(LIGHT_TEXT[0], LIGHT_TEXT[1], LIGHT_TEXT[2]);
    let dark = RgbColor::new(DARK_TEXT[0], DARK_TEXT[1], DARK_TEXT[2]);
    if contrast(bg, light) >= contrast(bg, dark) {
        light
    } else {
        dark
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtin_palettes_parse_cleanly() {
        let palettes = load_all_palettes();
        assert!(palettes.len() >= BUILTIN_PALETTES.len());
        let mint = palettes
            .iter()
            .find(|p| p.id == "Mint")
            .expect("Mint missing");
        assert!(!mint.light.is_dark);
        assert!(mint.dark.is_dark);
        let espresso = palettes
            .iter()
            .find(|p| p.id == "Espresso")
            .expect("Espresso missing");
        assert_eq!(espresso.display_name, "Espresso");
        assert!(espresso.dark.is_dark);
        let iterm2 = palettes
            .iter()
            .find(|p| p.id == "iTerm2")
            .expect("iTerm2 missing");
        assert_eq!(iterm2.display_name, "BlackProfundo iTerm");
        assert!(iterm2.dark.is_dark);
        assert!(!iterm2.light.is_dark);
        assert_eq!(iterm2.dark.background, RgbColor::new(0x00, 0x00, 0x00));
    }

    #[test]
    fn readable_text_picks_wcag_contrast() {
        let black = RgbColor::new(0, 0, 0);
        let white = RgbColor::new(255, 255, 255);
        assert_eq!(readable_text(black), white);
        assert_eq!(readable_text(white), RgbColor::new(0x1e, 0x1e, 0x1e));
    }
}
