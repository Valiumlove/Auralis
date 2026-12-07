//! Apple Design Skill Token System (`references/hig/color.md`, `liquid-glass.md`,
//! `typography.md`, `layout.md`, `accessibility.md`, `sidebars.md`, `buttons.md`)

/// Read the Windows application theme preference; missing or invalid values keep dark mode.
#[cfg(target_os = "windows")]
pub fn system_uses_light_theme() -> bool {
    if crate::test_sandbox::is_active() {
        return crate::test_sandbox::system_uses_light_theme();
    }
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };

    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    registry_theme_is_light(status.0, size, value)
}

#[cfg(not(target_os = "windows"))]
pub fn system_uses_light_theme() -> bool {
    crate::test_sandbox::is_active() && crate::test_sandbox::system_uses_light_theme()
}

#[cfg(any(target_os = "windows", test))]
fn registry_theme_is_light(status: u32, size: u32, value: u32) -> bool {
    status == 0 && size == std::mem::size_of::<u32>() as u32 && value != 0
}

/// Match only the documented theme notification name, without scanning arbitrary-length strings.
///
/// # Safety
/// `name` must be null or a valid null-terminated UTF-16 WM_SETTINGCHANGE string.
#[cfg(any(target_os = "windows", test))]
pub(crate) unsafe fn is_theme_setting_change(name: *const u16) -> bool {
    if name.is_null() {
        return false;
    }
    for (index, expected) in "ImmersiveColorSet".encode_utf16().chain(std::iter::once(0)).enumerate() {
        if unsafe { *name.add(index) } != expected {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: (r as f32) / 255.0,
            g: (g as f32) / 255.0,
            b: (b as f32) / 255.0,
            a,
        }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 1.0)
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let u = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * u,
            g: self.g + (other.g - self.g) * u,
            b: self.b + (other.b - self.b) * u,
            a: self.a + (other.a - self.a) * u,
        }
    }

    /// Porter-Duff source-over composition in the renderer's sRGB channel space.
    pub fn over(self, background: Self) -> Self {
        let alpha = self.a.clamp(0.0, 1.0);
        let background_alpha = background.a.clamp(0.0, 1.0);
        let output_alpha = alpha + background_alpha * (1.0 - alpha);
        if output_alpha <= f32::EPSILON {
            return Self::rgba(0, 0, 0, 0.0);
        }
        let blend = |foreground: f32, backdrop: f32| {
            (foreground * alpha + backdrop * background_alpha * (1.0 - alpha)) / output_alpha
        };
        Self {
            r: blend(self.r, background.r),
            g: blend(self.g, background.g),
            b: blend(self.b, background.b),
            a: output_alpha,
        }
    }

    /// Contrast after alpha composition over an opaque background.
    pub fn contrast_ratio_over(self, background: Self) -> f32 {
        self.over(background).contrast_ratio(background)
    }

    /// Move an unreadable foreground toward the better black/white endpoint.
    pub fn ensure_contrast(self, background: Self, minimum: f32) -> Self {
        if self.contrast_ratio_over(background) >= minimum {
            return self;
        }
        let black = Self::rgb(0, 0, 0);
        let white = Self::rgb(255, 255, 255);
        let endpoint = if black.contrast_ratio(background) >= white.contrast_ratio(background) {
            black
        } else {
            white
        };
        let mut low = 0.0;
        let mut high = 1.0;
        for _ in 0..24 {
            let midpoint = (low + high) * 0.5;
            if self.lerp(endpoint, midpoint).contrast_ratio_over(background) >= minimum {
                high = midpoint;
            } else {
                low = midpoint;
            }
        }
        self.lerp(endpoint, high)
    }

    /// Relative luminance per WCAG 2.1 (`accessibility.md › Vision`)
    pub fn relative_luminance(self) -> f32 {
        fn lin(c: f32) -> f32 {
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// WCAG contrast ratio against `bg` (must be >= 4.5:1 for <=17pt text, >= 3.0:1 for >=18pt/bold)
    pub fn contrast_ratio(self, bg: Self) -> f32 {
        let l1 = self.relative_luminance();
        let l2 = bg.relative_luminance();
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn center_x(self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn center_y(self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - dx * 2.0).max(0.0),
            h: (self.h - dy * 2.0).max(0.0),
        }
    }
}

/// Semantic Palette grounded in iPadOS 26 Apple Music Dark Mode & `apple-design-skill`:
/// - Strict two-layer rule (`liquid-glass.md`): Opaque semantic surfaces in Content Layer;
///   Liquid Glass ONLY on Functional Layer (Sidebar, Floating Top Nav, Floating MiniPlayer Capsule, Popovers).
/// - All text tokens verified >= 4.5:1 WCAG AA contrast on `#101013` / `#1A1A1F`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// Instance palette. Uppercase constants remain the exact legacy dark palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub bg_base: Color,
    pub bg_sidebar: Color,
    pub bg_card: Color,
    pub bg_card_hover: Color,
    pub bg_tertiary: Color,
    pub bg_settings: Color,
    pub bg_settings_card: Color,
    pub row_active: Color,
    pub sidebar_opaque: Color,
    pub sidebar_pill: Color,
    pub sidebar_selected: Color,
    pub glass_regular_fill: Color,
    pub glass_opaque_fallback: Color,
    pub glass_rim_light: Color,
    pub glass_rim_subtle: Color,
    pub glass_btn_fill: Color,
    pub glass_btn_hover: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub divider: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub shadow: Color,
    pub card_border: Color,
    pub hero_play_bg: Color,
    pub hero_play_fg: Color,
    pub signal_green: Color,
    pub signal_cyan: Color,
    pub signal_amber: Color,
    pub signal_purple: Color,
    /// Continuous appearance weight; boolean `is_light` is only for discrete OS state.
    pub light_mix: f32,
    pub is_light: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl Theme {
    pub const fn dark() -> Self {
        Self {
            bg_base: Self::BG_PRIMARY,
            bg_sidebar: Self::SIDEBAR_GLASS,
            bg_card: Self::BG_ELEVATED,
            bg_card_hover: Self::ROW_HOVER,
            bg_tertiary: Self::BG_TERTIARY,
            bg_settings: Color::rgb(8, 8, 10),
            bg_settings_card: Color::rgb(28, 28, 30),
            row_active: Self::ROW_ACTIVE,
            sidebar_opaque: Self::SIDEBAR_OPAQUE,
            sidebar_pill: Self::SIDEBAR_PILL,
            sidebar_selected: Self::SIDEBAR_SELECTED,
            glass_regular_fill: Self::GLASS_REGULAR_FILL,
            glass_opaque_fallback: Self::GLASS_OPAQUE_FALLBACK,
            glass_rim_light: Self::GLASS_RIM_LIGHT,
            glass_rim_subtle: Self::GLASS_RIM_SUBTLE,
            glass_btn_fill: Self::GLASS_BTN_FILL,
            glass_btn_hover: Self::GLASS_BTN_HOVER,
            text_primary: Self::TEXT_PRIMARY,
            text_secondary: Self::TEXT_SECONDARY,
            text_muted: Self::TEXT_MUTED,
            divider: Self::SEPARATOR,
            accent: Self::ACCENT_RED,
            accent_hover: Self::ACCENT_RED_HOVER,
            shadow: Color::rgb(0, 0, 0),
            card_border: Color::rgba(255, 255, 255, 0.065),
            hero_play_bg: Self::HERO_PLAY_BG,
            hero_play_fg: Self::HERO_PLAY_FG,
            signal_green: Self::SIGNAL_GREEN,
            signal_cyan: Self::SIGNAL_CYAN,
            signal_amber: Self::SIGNAL_AMBER,
            signal_purple: Self::SIGNAL_PURPLE,
            light_mix: 0.0,
            is_light: false,
        }
    }

    /// Off-white canvas, white cards and translucent dark separators.
    pub const fn light() -> Self {
        Self {
            bg_base: Color::rgb(244, 245, 247),
            bg_sidebar: Color::rgba(248, 248, 250, 0.96),
            bg_card: Color::rgb(255, 255, 255),
            bg_card_hover: Color::rgba(0, 0, 0, 0.06),
            bg_tertiary: Color::rgb(238, 240, 243),
            bg_settings: Color::rgb(244, 245, 247),
            bg_settings_card: Color::rgb(255, 255, 255),
            row_active: Color::rgba(175, 51, 74, 0.08),
            sidebar_opaque: Color::rgb(248, 248, 250),
            sidebar_pill: Color::rgba(0, 0, 0, 0.06),
            sidebar_selected: Color::rgba(0, 0, 0, 0.07),
            glass_regular_fill: Color::rgba(255, 255, 255, 0.90),
            glass_opaque_fallback: Color::rgb(250, 250, 252),
            glass_rim_light: Color::rgba(0, 0, 0, 0.08),
            glass_rim_subtle: Color::rgba(0, 0, 0, 0.06),
            glass_btn_fill: Color::rgba(255, 255, 255, 0.82),
            glass_btn_hover: Color::rgba(0, 0, 0, 0.07),
            text_primary: Color::rgb(26, 26, 31),
            text_secondary: Color::rgba(0, 0, 0, 0.60),
            text_muted: Color::rgba(0, 0, 0, 0.60),
            divider: Color::rgba(0, 0, 0, 0.075),
            accent: Color::rgb(175, 51, 74),
            accent_hover: Color::rgb(153, 43, 64),
            shadow: Color::rgba(0, 0, 0, 0.07),
            card_border: Color::rgba(0, 0, 0, 0.07),
            hero_play_bg: Color::rgb(26, 26, 31),
            hero_play_fg: Color::rgb(255, 255, 255),
            signal_green: Color::rgb(23, 122, 61),
            signal_cyan: Color::rgb(23, 110, 153),
            signal_amber: Color::rgb(128, 91, 0),
            signal_purple: Color::rgb(137, 57, 181),
            light_mix: 1.0,
            is_light: true,
        }
    }

    pub const fn from_mode(mode: ThemeMode, system_is_light: bool) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::System if system_is_light => Self::light(),
            ThemeMode::System => Self::dark(),
        }
    }

    pub fn mix_color(&self, dark: Color, light: Color) -> Color {
        if self.light_mix <= 0.0 { dark }
        else if self.light_mix >= 1.0 { light }
        else { dark.lerp(light, self.light_mix) }
    }

    pub fn mix_scalar(&self, dark: f32, light: f32) -> f32 {
        if self.light_mix <= 0.0 { dark }
        else if self.light_mix >= 1.0 { light }
        else { dark + (light - dark) * self.light_mix }
    }

    /// Interpolate every semantic color, preserving exact endpoint palettes.
    pub fn lerp(&self, target: &Self, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        if t <= 0.0 { return *self; }
        if t >= 1.0 { return *target; }
        macro_rules! interpolate {
            ($($field:ident),+ $(,)?) => {
                Self {
                    $($field: self.$field.lerp(target.$field, t),)+
                    light_mix: self.light_mix + (target.light_mix - self.light_mix) * t,
                    is_light: self.is_light,
                }
            };
        }
        interpolate!(bg_base, bg_sidebar, bg_card, bg_card_hover, bg_tertiary,
            bg_settings, bg_settings_card, row_active, sidebar_opaque, sidebar_pill,
            sidebar_selected, glass_regular_fill, glass_opaque_fallback, glass_rim_light,
            glass_rim_subtle, glass_btn_fill, glass_btn_hover, text_primary, text_secondary,
            text_muted, divider, accent, accent_hover, shadow, card_border, hero_play_bg,
            hero_play_fg, signal_green, signal_cyan, signal_amber, signal_purple)
    }

    /// Resolve legacy semantic tokens without altering fixed content colors.
    pub fn resolve(self, dark_token: Color) -> Color {
        let pairs = [
            (Self::BG_PRIMARY, self.bg_base),
            (Self::BG_ELEVATED, self.bg_card),
            (Self::BG_TERTIARY, self.bg_tertiary),
            (Self::ROW_HOVER, self.bg_card_hover),
            (Self::ROW_ACTIVE, self.row_active),
            (Self::SIDEBAR_GLASS, self.bg_sidebar),
            (Self::SIDEBAR_OPAQUE, self.sidebar_opaque),
            (Self::SIDEBAR_PILL, self.sidebar_pill),
            (Self::SIDEBAR_SELECTED, self.sidebar_selected),
            (Self::GLASS_REGULAR_FILL, self.glass_regular_fill),
            (Self::GLASS_OPAQUE_FALLBACK, self.glass_opaque_fallback),
            (Self::GLASS_RIM_LIGHT, self.glass_rim_light),
            (Self::GLASS_RIM_SUBTLE, self.glass_rim_subtle),
            (Self::GLASS_BTN_FILL, self.glass_btn_fill),
            (Self::GLASS_BTN_HOVER, self.glass_btn_hover),
            (Self::TEXT_PRIMARY, self.text_primary),
            (Self::TEXT_SECONDARY, self.text_secondary),
            (Self::TEXT_MUTED, self.text_muted),
            (Self::SEPARATOR, self.divider),
            (Self::ACCENT_RED, self.accent),
            (Self::ACCENT_RED_HOVER, self.accent_hover),
            (Self::HERO_PLAY_BG, self.hero_play_bg),
            (Self::HERO_PLAY_FG, self.hero_play_fg),
            (Self::SIGNAL_GREEN, self.signal_green),
            (Self::SIGNAL_CYAN, self.signal_cyan),
            (Self::SIGNAL_AMBER, self.signal_amber),
            (Self::SIGNAL_PURPLE, self.signal_purple),
        ];
        pairs.into_iter().find_map(|(original, resolved)| {
            (original == dark_token).then_some(resolved)
        }).unwrap_or(dark_token)
    }

    /// An opaque pastel canvas in light mode; dark artwork colors pass through.
    /// Limit HSL saturation to 35%, lightness to 55-75%, then apply a 15% tint.
    pub fn album_background(self, album_color: Color) -> Color {
        if self.light_mix <= 0.0 {
            return album_color;
        }
        let maximum = album_color.r.max(album_color.g).max(album_color.b);
        let minimum = album_color.r.min(album_color.g).min(album_color.b);
        let chroma = maximum - minimum;
        let lightness = (maximum + minimum) * 0.5;
        let saturation = if chroma <= f32::EPSILON {
            0.0
        } else {
            chroma / (1.0 - (2.0 * lightness - 1.0).abs()).max(f32::EPSILON)
        };
        let hue = if chroma <= f32::EPSILON {
            0.0
        } else if maximum == album_color.r {
            ((album_color.g - album_color.b) / chroma).rem_euclid(6.0)
        } else if maximum == album_color.g {
            (album_color.b - album_color.r) / chroma + 2.0
        } else {
            (album_color.r - album_color.g) / chroma + 4.0
        };
        let lightness = lightness.clamp(0.55, 0.75);
        let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation.min(0.35);
        let secondary = chroma * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match hue as u8 {
            0 => (chroma, secondary, 0.0),
            1 => (secondary, chroma, 0.0),
            2 => (0.0, chroma, secondary),
            3 => (0.0, secondary, chroma),
            4 => (secondary, 0.0, chroma),
            _ => (chroma, 0.0, secondary),
        };
        let offset = lightness - chroma * 0.5;
        let light = Color { r: r + offset, g: g + offset, b: b + offset, a: 0.15 }
            .over(Self::light().bg_base);
        self.mix_color(album_color, light)
    }

    // --- Content Layer Semantic Surfaces (`color.md › Mobile`, `dark-mode.md`) ---
    /// Primary content canvas (`#101013` obsidian base matching iPad Apple Music screenshot)
    pub const BG_PRIMARY: Color = Color::rgb(16, 16, 19);
    /// Secondary grouped card / settings surface (`#1A1A1F`, opaque — never glass in content layer!)
    pub const BG_ELEVATED: Color = Color::rgb(26, 26, 31);
    /// Tertiary nested surface (`#24242B`)
    pub const BG_TERTIARY: Color = Color::rgb(36, 36, 43);
    /// Subtle row hover tint in content lists
    pub const ROW_HOVER: Color = Color::rgba(255, 255, 255, 0.048);
    /// Active/playing row highlight
    pub const ROW_ACTIVE: Color = Color::rgba(250, 45, 72, 0.11);

    // --- Functional Layer Liquid Glass Materials (`liquid-glass.md`) ---
    /// Sidebar warm-dark regular material (`#1B191E` @ 88% over extended backdrop; 100% when Reduce Transparency)
    pub const SIDEBAR_GLASS: Color = Color::rgba(27, 25, 30, 0.90);
    pub const SIDEBAR_OPAQUE: Color = Color::rgb(26, 24, 29);
    /// Sidebar search & top pill fill (`#2B2930`)
    pub const SIDEBAR_PILL: Color = Color::rgb(43, 41, 48);
    /// Selected sidebar item capsule (`rgba(255,255,255,0.095)`)
    pub const SIDEBAR_SELECTED: Color = Color::rgba(255, 255, 255, 0.095);

    /// Floating MiniPlayer & Floating Toolbar Liquid Glass tint (`liquid-glass.md › Regular`)
    /// Crystal-clear iPadOS 26 translucent optical glaze — lets vibrant refracted covers shine right
    /// through while optical icon/text shadows preserve crisp legibility over bright album art!
    pub const GLASS_REGULAR_FILL: Color = Color::rgba(16, 18, 24, 0.20);
    pub const GLASS_OPAQUE_FALLBACK: Color = Color::rgb(34, 34, 40);
    /// Specular 1px top/bottom vertical glass highlight rim
    pub const GLASS_RIM_LIGHT: Color = Color::rgba(255, 255, 255, 0.44);
    pub const GLASS_RIM_SUBTLE: Color = Color::rgba(255, 255, 255, 0.14);
    /// Floating button circle (`<`, `>`, `•••`, window controls)
    pub const GLASS_BTN_FILL: Color = Color::rgba(18, 20, 26, 0.24);
    pub const GLASS_BTN_HOVER: Color = Color::rgba(36, 40, 50, 0.34);

    // --- Foreground Labels & Separators (`color.md`, `accessibility.md` >= 4.5:1) ---
    /// Primary Label (`#F5F5F7` -> 17.3:1 on BG_PRIMARY)
    pub const TEXT_PRIMARY: Color = Color::rgb(245, 245, 247);
    /// Secondary Label (`#9A9AA2` -> 6.8:1 on BG_PRIMARY, passes WCAG AA 4.5:1 at 12pt+)
    pub const TEXT_SECONDARY: Color = Color::rgb(154, 154, 162);
    /// Muted / Caption Label (`#8A8A93` -> 5.5:1 on BG_PRIMARY, passes WCAG AA 4.5:1)
    pub const TEXT_MUTED: Color = Color::rgb(138, 138, 147);
    /// Hairline inset separator (`rgba(255, 255, 255, 0.075)`)
    pub const SEPARATOR: Color = Color::rgba(255, 255, 255, 0.075);

    // --- Brand & Semantic Signals (`branding.md`, `buttons.md`) ---
    /// Apple Music Signature Crimson (`#FA2D48`) — used sparingly for sidebar glyphs & active accents
    pub const ACCENT_RED: Color = Color::rgb(250, 45, 72);
    pub const ACCENT_RED_HOVER: Color = Color::rgb(255, 69, 93);
    /// Hero Primary Call-to-Action Pill (`#FFFFFF` bg + `#0A0A0D` text = 19.4:1 contrast, matching screenshot `▶ 播放`)
    pub const HERO_PLAY_BG: Color = Color::rgb(255, 255, 255);
    pub const HERO_PLAY_FG: Color = Color::rgb(10, 10, 13);

    /// Semantic audio telemetry signals (paired with text/shape labels, never color-only per `accessibility.md`)
    pub const SIGNAL_GREEN: Color = Color::rgb(48, 209, 88);
    pub const SIGNAL_CYAN: Color = Color::rgb(50, 173, 230);
    pub const SIGNAL_AMBER: Color = Color::rgb(255, 214, 10);
    pub const SIGNAL_PURPLE: Color = Color::rgb(191, 90, 242);

    // --- Layout & Sizing Constants (`layout.md`, `sidebars.md`, `accessibility.md`) ---
    pub const SIDEBAR_WIDTH: f32 = 264.0;
    /// Exact square window size (DIP) for Minimal Mode (matches sidebar width!)
    pub const MINIMAL_MODE_SIZE: f32 = Self::SIDEBAR_WIDTH;
    pub const SIDEBAR_AUTO_COLLAPSE_WIDTH: f32 = 860.0;
    pub const TRACK_ROW_HEIGHT: f32 = 56.0;
    pub const MINI_PLAYER_HEIGHT: f32 = 62.0;
    pub const MINI_PLAYER_BOTTOM_MARGIN: f32 = 14.0;
    pub const MINI_PLAYER_MAX_WIDTH: f32 = 760.0;

    /// Unified Top Bar Geometry: strict horizontal centerline at `Y = 31.0` across Sidebar, Content & Lyrics!
    pub const TOP_BAR_Y: f32 = 14.0;
    pub const TOP_BAR_H: f32 = 34.0;
    pub const TOP_BAR_RADIUS: f32 = 17.0;
}

/// Retargetable color transition. Startup installs the palette without a flash from defaults.
#[derive(Clone, Debug, Default)]
pub struct ThemeTransition {
    current: Theme,
    from: Theme,
    target: Theme,
    elapsed: f32,
    initialized: bool,
}

impl ThemeTransition {
    pub const DURATION_SECONDS: f32 = 0.2;

    pub fn current(&self) -> Theme { self.current }

    pub fn is_active(&self) -> bool { self.initialized && self.current != self.target }

    pub fn advance(&mut self, target: Theme, delta_seconds: f32) -> Theme {
        if !self.initialized {
            self.initialized = true;
            self.current = target;
            self.from = target;
            self.target = target;
            return target;
        }
        if target != self.target {
            // Reverse from the last displayed palette rather than an old endpoint.
            self.from = self.current;
            self.target = target;
            self.elapsed = 0.0;
            return self.current;
        }
        if self.is_active() {
            let delta = if delta_seconds.is_finite() { delta_seconds.max(0.0) } else { 0.0 };
            self.elapsed = (self.elapsed + delta).min(Self::DURATION_SECONDS);
            let progress = (self.elapsed / Self::DURATION_SECONDS).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - progress).powi(3);
            self.current = if progress >= 1.0 { self.target }
                else { self.from.lerp(&self.target, eased) };
        }
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::{Color, Theme, ThemeMode};

    #[test]
    fn transition_has_exact_endpoints_cubic_ease_and_no_retarget_jump() {
        let dark = Theme::dark();
        let light = Theme::light();
        let mut transition = super::ThemeTransition::default();
        assert_eq!(transition.advance(dark, 5.0), dark);
        assert!(!transition.is_active());
        assert_eq!(transition.advance(light, 0.1), dark);
        assert!(transition.is_active());
        let middle = transition.advance(light, 0.1);
        assert_eq!(middle, dark.lerp(&light, 0.875));
        assert_eq!(transition.advance(dark, 0.03), middle);
        assert_eq!(transition.advance(dark, 0.2), dark);
        assert!(!transition.is_active());
        assert_eq!(transition.advance(light, 0.0), dark);
        transition.advance(light, 0.1);
        assert_eq!(transition.advance(light, 0.1), light);
        assert!(!transition.is_active());
        assert_eq!(dark.lerp(&light, 0.0), dark);
        assert_eq!(dark.lerp(&light, 1.0), light);
    }

    #[test]
    fn transition_ignores_invalid_delta_and_keeps_startup_palette() {
        let mut transition = super::ThemeTransition::default();
        assert_eq!(transition.advance(Theme::light(), 0.0), Theme::light());
        transition.advance(Theme::dark(), 0.0);
        assert_eq!(transition.advance(Theme::dark(), f32::NAN), Theme::light());
        assert_eq!(transition.advance(Theme::dark(), -1.0), Theme::light());
        assert_eq!(transition.advance(Theme::dark(), 1.0), Theme::dark());
    }

    #[test]
    fn registry_theme_read_requires_successful_dword_and_defaults_to_dark() {
        assert!(super::registry_theme_is_light(0, 4, 1));
        assert!(!super::registry_theme_is_light(0, 4, 0));
        assert!(!super::registry_theme_is_light(2, 4, 1));
        assert!(!super::registry_theme_is_light(5, 4, 1));
        assert!(!super::registry_theme_is_light(0, 2, 1));
        assert!(!super::registry_theme_is_light(0, 0, 1));
    }

    #[test]
    fn system_theme_reads_the_injected_test_preference() {
        crate::test_sandbox::with_system_theme(true, || {
            assert!(super::system_uses_light_theme());
        });
        crate::test_sandbox::with_system_theme(false, || {
            assert!(!super::system_uses_light_theme());
        });
    }

    #[test]
    fn theme_setting_change_matches_exact_null_terminated_name() {
        assert!(!unsafe { super::is_theme_setting_change(std::ptr::null()) });
        for (name, expected) in [
            ("ImmersiveColorSet", true),
            ("", false),
            ("ImmersiveColor", false),
            ("ImmersiveColorSetExtra", false),
            ("immersivecolorset", false),
            ("Environment", false),
        ] {
            let utf16: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            assert_eq!(unsafe { super::is_theme_setting_change(utf16.as_ptr()) }, expected, "{name}");
        }
    }

    #[test]
    fn theme_mode_serializes_stable_config_values() {
        assert_eq!(ThemeMode::default(), ThemeMode::System);
        for (mode, json) in [
            (ThemeMode::System, "\"system\""),
            (ThemeMode::Light, "\"light\""),
            (ThemeMode::Dark, "\"dark\""),
        ] {
            assert_eq!(serde_json::to_string(&mode).unwrap(), json);
            assert_eq!(serde_json::from_str::<ThemeMode>(json).unwrap(), mode);
        }
    }

    #[test]
    fn dark_theme_keeps_legacy_colors_exact() {
        let theme = Theme::dark();
        assert_eq!(theme.bg_base, Theme::BG_PRIMARY);
        assert_eq!(theme.bg_card, Theme::BG_ELEVATED);
        assert_eq!(theme.bg_sidebar, Theme::SIDEBAR_GLASS);
        assert_eq!(theme.text_primary, Theme::TEXT_PRIMARY);
        assert_eq!(theme.text_secondary, Theme::TEXT_SECONDARY);
        assert_eq!(theme.divider, Theme::SEPARATOR);
        assert_eq!(theme.accent, Theme::ACCENT_RED);
        assert_eq!(theme.bg_settings, Color::rgb(8, 8, 10));
        assert_eq!(theme.bg_settings_card, Color::rgb(28, 28, 30));
        assert!(!theme.is_light);
        assert_eq!(Theme::default(), theme);
    }

    #[test]
    fn light_text_passes_contrast_after_alpha_composition() {
        let theme = Theme::light();
        let album_colors = [
            Color::rgb(0, 0, 0), Color::rgb(255, 255, 255),
            Color::rgb(255, 0, 0), Color::rgb(0, 255, 0),
            Color::rgb(0, 0, 255), Color::rgb(255, 0, 255),
        ];
        let mut backgrounds = vec![
            theme.bg_base, theme.bg_card, theme.bg_tertiary,
            theme.bg_settings, theme.bg_settings_card,
            theme.bg_sidebar.over(theme.bg_base), theme.sidebar_opaque,
            theme.sidebar_selected.over(theme.sidebar_opaque),
            theme.bg_card_hover.over(theme.bg_card),
            theme.glass_regular_fill.over(theme.bg_base),
            theme.row_active.over(theme.bg_card),
        ];
        backgrounds.extend(album_colors.map(|color| theme.album_background(color)));
        for background in backgrounds {
            for text in [theme.text_primary, theme.text_secondary, theme.text_muted, theme.accent] {
                assert!(text.contrast_ratio_over(background) >= 4.5,
                    "foreground {text:?}, background {background:?}: {}",
                    text.contrast_ratio_over(background));
            }
        }
    }

    #[test]
    fn light_theme_has_requested_canvas_and_bounded_album_tint() {
        let theme = Theme::light();
        assert_eq!(theme.bg_base, Color::rgb(244, 245, 247));
        assert_eq!(theme.bg_card, Color::rgb(255, 255, 255));
        assert_eq!(theme.text_primary, Color::rgb(26, 26, 31));
        for r in [0, 64, 128, 192, 255] {
            for g in [0, 64, 128, 192, 255] {
                for b in [0, 64, 128, 192, 255] {
                    let sample = Color::rgb(r, g, b);
                    let tint = theme.album_background(sample);
                    assert_eq!(tint.a, 1.0);
                    assert!(tint.r > 0.85 && tint.g > 0.85 && tint.b > 0.85);
                    assert!(theme.text_secondary.contrast_ratio_over(tint) >= 4.5);
                    assert_eq!(Theme::dark().album_background(sample), sample);
                }
            }
        }
    }

    #[test]
    fn translucent_color_contrast_is_measured_as_rendered() {
        let white = Color::rgb(255, 255, 255);
        let translucent_black = Color::rgba(0, 0, 0, 0.1);
        assert!(translucent_black.contrast_ratio(white) > 20.0);
        assert!(translucent_black.contrast_ratio_over(white) < 1.5);
        assert!(translucent_black.ensure_contrast(white, 4.5).contrast_ratio_over(white) >= 4.5);
    }

    #[test]
    fn theme_mode_resolves_explicit_and_system_choices() {
        assert_eq!(Theme::from_mode(ThemeMode::Dark, true), Theme::dark());
        assert_eq!(Theme::from_mode(ThemeMode::Light, false), Theme::light());
        assert_eq!(Theme::from_mode(ThemeMode::System, true), Theme::light());
        assert_eq!(Theme::from_mode(ThemeMode::System, false), Theme::dark());
    }
}
