//! The settings of the application, shared by the display window and the
//! settings window, and kept in a small text file next to the executable.

use std::{fmt::Write as _, fs, io, path::PathBuf};

/// The embedded font (Nabla)
pub(crate) const UI_FONT: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/Nabla.ttf"));
pub(crate) const UI_FONT_NAME: &str = "Nabla";

/// The type of number which the app represents
pub(crate) type NumberType = usize;

/// The file the settings are stored in, next to the executable.
const SETTINGS_FILE: &str = "nummernanzeige-einstellungen.txt";

/// The enum defining the History coloring method
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryColorMethod {
    /// Do nothing (color is unified)
    None,
    /// Lightens/Darkens by setting the Hsla value
    Hsla,
    /// Fades to transparent by setting the opacity
    Opacity,
}

impl HistoryColorMethod {
    pub(crate) const ALL: [Self; 3] = [Self::None, Self::Hsla, Self::Opacity];

    /// The name shown in the settings window.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::None => "Keine",
            Self::Hsla => "Helligkeit",
            Self::Opacity => "Transparenz",
        }
    }

    /// The name used in the settings file.
    fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Hsla => "hsla",
            Self::Opacity => "opacity",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.key() == key)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AppSettings {
    /// Amount of numbers kept in the history
    pub(crate) history_length: usize,
    /// Whether the current number moves to the history by itself
    pub(crate) demotion_timer_enabled: bool,
    /// After how long it does so, in milliseconds
    pub(crate) demotion_timer_duration: u64,
    /// Colors, as 0xRRGGBB
    pub(crate) window_bg_color: u32,
    pub(crate) divider_color: u32,
    pub(crate) number_color: u32,
    /// Color of the headings ("Now starting:", "Recently played:")
    pub(crate) label_color: u32,
    /// Font size of the headings, in pixels
    pub(crate) label_size: u32,
    /// Font sizes and spacing, in pixels
    pub(crate) current_number_size: u32,
    pub(crate) history_max_size: u32,
    pub(crate) history_entry_gap: u32,
    /// How older history entries fade
    pub(crate) history_color_mode: HistoryColorMethod,
    /// Font family of the numbers
    pub(crate) font: String,
    /// Whether a new number is animated at all
    pub(crate) appear_animation_enabled: bool,
    /// Appear animation: grow, hold and settle durations in milliseconds,
    /// and the peak size (1.0 = 100%)
    pub(crate) appear_grow_duration: u32,
    pub(crate) appear_hold_duration: u32,
    pub(crate) appear_settle_duration: u32,
    pub(crate) appear_peak_scale: f32,
    /// The display showing the numbers, as its UUID; None for the primary one
    pub(crate) display: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            history_length: 10,
            demotion_timer_enabled: false,
            demotion_timer_duration: 5000,
            window_bg_color: 0x171717,
            divider_color: 0xe2e8f0,
            number_color: 0xe2e8f0,
            label_color: 0xe2e8f0,
            label_size: 48,
            current_number_size: 96,
            history_max_size: 96,
            history_entry_gap: 32,
            history_color_mode: HistoryColorMethod::Opacity,
            font: UI_FONT_NAME.to_owned(),
            appear_animation_enabled: true,
            appear_grow_duration: 500,
            appear_hold_duration: 1500,
            appear_settle_duration: 500,
            appear_peak_scale: 3.0,
            display: None,
        }
    }
}

impl AppSettings {
    /// The length of the appear animation, in milliseconds.
    pub(crate) fn appear_total_duration(&self) -> u64 {
        u64::from(self.appear_grow_duration)
            + u64::from(self.appear_hold_duration)
            + u64::from(self.appear_settle_duration)
    }

    /// Loads the settings file. Missing or unreadable values keep their
    /// defaults, so an old or hand-edited file never prevents the start.
    pub(crate) fn load() -> Self {
        let mut settings = Self::default();
        let Some(text) = settings_path().and_then(|path| fs::read_to_string(path).ok()) else {
            return settings;
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            settings.apply(key.trim(), value.trim());
        }
        settings
    }

    fn apply(&mut self, key: &str, value: &str) {
        fn color(value: &str) -> Option<u32> {
            u32::from_str_radix(value.strip_prefix('#')?, 16)
                .ok()
                .filter(|color| *color <= 0xff_ffff)
        }
        fn flag(value: &str) -> Option<bool> {
            match value {
                "ja" => Some(true),
                "nein" => Some(false),
                _ => None,
            }
        }
        macro_rules! set {
            ($field:ident, $parsed:expr) => {
                if let Some(parsed) = $parsed {
                    self.$field = parsed;
                }
            };
        }
        match key {
            "history_length" => set!(history_length, value.parse().ok()),
            "demotion_timer_enabled" => set!(demotion_timer_enabled, flag(value)),
            "demotion_timer_duration" => set!(demotion_timer_duration, value.parse().ok()),
            "window_bg_color" => set!(window_bg_color, color(value)),
            "divider_color" => set!(divider_color, color(value)),
            "number_color" => set!(number_color, color(value)),
            "label_color" => set!(label_color, color(value)),
            "label_size" => set!(label_size, value.parse().ok()),
            "current_number_size" => set!(current_number_size, value.parse().ok()),
            "history_max_size" => set!(history_max_size, value.parse().ok()),
            "history_entry_gap" => set!(history_entry_gap, value.parse().ok()),
            "history_color_mode" => {
                set!(history_color_mode, HistoryColorMethod::from_key(value))
            }
            "font" if !value.is_empty() => self.font = value.to_owned(),
            "appear_animation_enabled" => set!(appear_animation_enabled, flag(value)),
            "appear_grow_duration" => set!(appear_grow_duration, value.parse().ok()),
            "appear_hold_duration" => set!(appear_hold_duration, value.parse().ok()),
            "appear_settle_duration" => set!(appear_settle_duration, value.parse().ok()),
            "appear_peak_scale" => set!(
                appear_peak_scale,
                value.parse().ok().filter(|scale: &f32| scale.is_finite())
            ),
            "display" => self.display = (!value.is_empty()).then(|| value.to_owned()),
            _ => {}
        }
    }

    /// Writes the settings file.
    pub(crate) fn save(&self) -> io::Result<()> {
        let path = settings_path().ok_or_else(|| io::Error::other("Programmordner unbekannt"))?;
        let flag = |value: bool| if value { "ja" } else { "nein" };
        let mut text = String::from(
            "# Einstellungen der Nummernanzeige. Werden vom Programm geschrieben;\n\
             # Änderungen von Hand sind möglich, solange es nicht läuft.\n",
        );
        let _ = writeln!(text, "history_length = {}", self.history_length);
        let _ = writeln!(text, "demotion_timer_enabled = {}", flag(self.demotion_timer_enabled));
        let _ = writeln!(text, "demotion_timer_duration = {}", self.demotion_timer_duration);
        let _ = writeln!(text, "window_bg_color = #{:06x}", self.window_bg_color);
        let _ = writeln!(text, "divider_color = #{:06x}", self.divider_color);
        let _ = writeln!(text, "number_color = #{:06x}", self.number_color);
        let _ = writeln!(text, "label_color = #{:06x}", self.label_color);
        let _ = writeln!(text, "label_size = {}", self.label_size);
        let _ = writeln!(text, "current_number_size = {}", self.current_number_size);
        let _ = writeln!(text, "history_max_size = {}", self.history_max_size);
        let _ = writeln!(text, "history_entry_gap = {}", self.history_entry_gap);
        let _ = writeln!(text, "history_color_mode = {}", self.history_color_mode.key());
        let _ = writeln!(text, "font = {}", self.font);
        let _ = writeln!(
            text,
            "appear_animation_enabled = {}",
            flag(self.appear_animation_enabled)
        );
        let _ = writeln!(text, "appear_grow_duration = {}", self.appear_grow_duration);
        let _ = writeln!(text, "appear_hold_duration = {}", self.appear_hold_duration);
        let _ = writeln!(text, "appear_settle_duration = {}", self.appear_settle_duration);
        let _ = writeln!(text, "appear_peak_scale = {}", self.appear_peak_scale);
        let _ = writeln!(text, "display = {}", self.display.as_deref().unwrap_or_default());
        fs::write(path, text)
    }
}

fn settings_path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(SETTINGS_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_values_round_trip_and_bad_values_keep_defaults() {
        let mut settings = AppSettings::default();
        for (key, value) in [
            ("history_length", "4"),
            ("demotion_timer_enabled", "ja"),
            ("number_color", "#ff8000"),
            ("history_color_mode", "hsla"),
            ("appear_peak_scale", "2.5"),
            ("current_number_size", "groß"),
            ("divider_color", "#1234567"),
        ] {
            settings.apply(key, value);
        }
        assert_eq!(settings.history_length, 4);
        assert!(settings.demotion_timer_enabled);
        assert_eq!(settings.number_color, 0xff8000);
        assert_eq!(settings.history_color_mode, HistoryColorMethod::Hsla);
        assert_eq!(settings.appear_peak_scale, 2.5);
        assert_eq!(settings.current_number_size, 96);
        assert_eq!(settings.divider_color, 0xe2e8f0);
    }
}
