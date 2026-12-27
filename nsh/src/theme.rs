//! Colors, text and motion of DESIGN.md.

use std::collections::BTreeMap;

use heimdall_types::Colors;
use nsh_core::element::{LayoutCurve, LayoutTransition};
use nsh_core::prelude::*;

macro_rules! palette {
    ($($role:ident $name:literal $light:literal $dark:literal,)*) => {
        /// The Material roles that `SystemColors.kt` reads from the wallpaper.
        #[derive(Clone, Copy, PartialEq)]
        pub struct Palette {
            $(pub $role: AdaptiveColor,)*
        }

        /// The same values as the style sheet of the app, for the first frame and for
        /// before Android 12.
        impl Default for Palette {
            fn default() -> Self {
                Self {
                    $($role: AdaptiveColor::rgb($light, $dark),)*
                }
            }
        }

        impl From<&Colors> for Palette {
            fn from(colors: &Colors) -> Self {
                let fallback = Self::default();
                Self {
                    $($role: read(colors, $name).unwrap_or(fallback.$role),)*
                }
            }
        }
    };
}

palette! {
    primary "primary" 0x196b52 0x8ad6b7,
    on_primary "on-primary" 0xffffff 0x003829,
    primary_container "primary-container" 0xa5f2d3 0x00513c,
    on_primary_container "on-primary-container" 0x00513c 0xa5f2d3,
    secondary_container "secondary-container" 0xcee9db 0x354c42,
    on_secondary_container "on-secondary-container" 0x354c42 0xcee9db,
    tertiary "tertiary" 0x3f6375 0xa7cce0,
    on_tertiary "on-tertiary" 0xffffff 0x0a3445,
    tertiary_container "tertiary-container" 0xc2e8fd 0x264b5c,
    on_tertiary_container "on-tertiary-container" 0x264b5c 0xc2e8fd,
    error "error" 0xba1a1a 0xffb4ab,
    on_error "on-error" 0xffffff 0x690005,
    error_container "error-container" 0xffdad6 0x93000a,
    on_error_container "on-error-container" 0x93000a 0xffdad6,
    on_surface "on-surface" 0x171d1a 0xdee4df,
    on_surface_variant "on-surface-variant" 0x404944 0xbfc9c2,
    surface_bright "surface-bright" 0xf5fbf6 0x343b37,
    surface_container_low "surface-container-low" 0xeff5f0 0x171d1a,
    surface_container "surface-container" 0xe9efea 0x1b211e,
    surface_container_high "surface-container-high" 0xe4eae5 0x252b28,
    surface_container_highest "surface-container-highest" 0xdee4df 0x303633,
    inverse_surface "inverse-surface" 0x2c322f 0xdee4df,
    inverse_on_surface "inverse-on-surface" 0xecf2ed 0x2c322f,
}

fn read(colors: &Colors, name: &str) -> Option<AdaptiveColor> {
    let read = |theme: &BTreeMap<String, String>| theme.get(name)?.parse::<Rgba>().ok();
    Some(AdaptiveColor::new(
        read(&colors.light)?,
        read(&colors.dark)?,
    ))
}

#[derive(Clone, Copy)]
pub struct Theme(pub Signal<Palette>);

impl Theme {
    /// Follows the wallpaper: `theme.color(|p| p.primary)`.
    pub fn color(
        self,
        role: fn(&Palette) -> AdaptiveColor,
    ) -> impl Fn() -> AdaptiveColor + Copy + 'static {
        move || self.0.with(role)
    }
}

/// The text roles of the app.
#[derive(Clone, Copy)]
pub enum Type {
    HeadlineMedium,
    HeadlineSmall,
    TitleLarge,
    TitleMedium,
    LabelLarge,
    BodyLarge,
    BodyMedium,
}

struct Scale {
    size: f32,
    line_height: f32,
    weight: u16,
    /// How much of the enlargement of Android it takes, as headings grow less.
    growth: f32,
}

impl Type {
    fn scale(self) -> Scale {
        let (size, line_height, weight, growth) = match self {
            Self::HeadlineMedium => (28.0, 1.22, 560, 0.33),
            Self::HeadlineSmall => (24.0, 1.3, 520, 0.5),
            Self::TitleLarge => (22.0, 1.27, 480, 0.6),
            Self::TitleMedium => (16.0, 1.45, 560, 0.75),
            Self::LabelLarge => (14.0, 1.43, 600, 0.86),
            Self::BodyLarge => (16.0, 1.5, 400, 0.75),
            Self::BodyMedium => (14.0, 1.43, 400, 0.86),
        };
        Scale {
            size,
            line_height,
            weight,
            growth,
        }
    }

    /// The height of one line, with the font size of the person.
    pub fn line(self) -> f32 {
        self.size() * self.scale().line_height
    }

    /// The size of the font for the enlargement in use.
    fn size(self) -> f32 {
        let Scale { size, growth, .. } = self.scale();
        size * (1.0 + (font_scale() - 1.0) * growth)
    }
}

pub fn words(
    content: impl IntoReactive<SharedString>,
    kind: Type,
    color: impl Fn() -> AdaptiveColor + 'static,
) -> Text {
    let scale = kind.scale();
    text(content)
        // `Type::size` already follows it, less for the headings.
        .allow_font_scaling(false)
        .text_size(move || px(kind.size()))
        .line_height(move || px(kind.line()))
        .font_weight(FontWeight(scale.weight))
        .text_color(color)
}

/// From here on the layout adapts to enlarged text.
pub fn is_large_text() -> bool {
    font_scale() >= 1.3
}

/// List on the left, panel on the right.
pub fn is_wide() -> bool {
    window().width.0 >= 600.0
}

/// What the system bar covers at the bottom, and some air where there is none.
pub fn safe_bottom() -> f32 {
    safe_area().bottom.0.max(8.0)
}

pub const EASE_OUT: Easing = Easing::Bezier(0.2, 0.0, 0.0, 1.0);
pub const EASE_OUT_LONG: Easing = Easing::Bezier(0.16, 1.0, 0.3, 1.0);

/// The panel changing height.
pub fn panel_motion() -> LayoutTransition {
    LayoutTransition::new(LayoutCurve::EaseOut, 350.0)
}
