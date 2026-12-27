//! Material roles from the wallpaper, read by `SystemColors.kt`.

use std::collections::BTreeMap;

use heimdall_types::Colors;
use nsh_core::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub surface: AdaptiveColor,
    pub item: AdaptiveColor,
    pub text: AdaptiveColor,
    pub quiet_text: AdaptiveColor,
    pub panel: AdaptiveColor,
    pub on_panel: AdaptiveColor,
    pub button: AdaptiveColor,
    pub on_button: AdaptiveColor,
}

impl Default for Palette {
    /// Neutral, for the first frame and for before Android 12.
    fn default() -> Self {
        let strong = AdaptiveColor::rgb(0x1b1b1b, 0xe5e5e5);
        let weak = AdaptiveColor::rgb(0xffffff, 0x1b1b1b);
        Self {
            surface: AdaptiveColor::rgb(0xeeeeee, 0x121212),
            item: AdaptiveColor::rgb(0xfafafa, 0x2a2a2a),
            text: strong,
            quiet_text: AdaptiveColor::rgb(0x474747, 0xc6c6c6),
            panel: AdaptiveColor::rgb(0xdddddd, 0x353535),
            on_panel: strong,
            button: strong,
            on_button: weak,
        }
    }
}

impl From<&Colors> for Palette {
    fn from(colors: &Colors) -> Self {
        let fallback = Self::default();
        let role = |name: &str, fallback| role(colors, name).unwrap_or(fallback);
        Self {
            surface: role("surface-container", fallback.surface),
            item: role("surface-bright", fallback.item),
            text: role("on-surface", fallback.text),
            quiet_text: role("on-surface-variant", fallback.quiet_text),
            panel: role("primary-container", fallback.panel),
            on_panel: role("on-primary-container", fallback.on_panel),
            button: role("primary", fallback.button),
            on_button: role("on-primary", fallback.on_button),
        }
    }
}

fn role(colors: &Colors, name: &str) -> Option<AdaptiveColor> {
    let read = |theme: &BTreeMap<String, String>| theme.get(name)?.parse::<Rgba>().ok();
    Some(AdaptiveColor::new(
        read(&colors.light)?,
        read(&colors.dark)?,
    ))
}
