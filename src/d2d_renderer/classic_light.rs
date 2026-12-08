//! Classic-only pastel artwork background. The dark mesh and other presets do not use this model.
//!
//! Reuse the decoded cover's quadrant palette instead of sampling or decoding artwork again.
//! Upper-left, upper-right and the merged lower half retain three independent regional hues.

use crate::theme::Color;

pub(crate) const SATURATION_MIN: f32 = 0.35;
pub(crate) const SATURATION_MAX: f32 = 0.55;
pub(crate) const LIGHTNESS_MIN: f32 = 0.88;
pub(crate) const LIGHTNESS_MAX: f32 = 0.92;
pub(crate) const RECOVER_DARK_FADE_LIGHTNESS_MIN: f32 = 0.10;
pub(crate) const RECOVER_DARK_FADE_LIGHTNESS_MAX: f32 = 0.18;
pub(crate) const RECOVER_DARK_FADE_SATURATION_MAX: f32 = 0.55;
/// Do not introduce a hue into grayscale artwork or amplify near-neutral compression noise.
pub(crate) const NEUTRAL_CHROMA: f32 = 0.02;
/// Reuse Classic's existing ambient phase, rather than starting a new animation timer.
pub(crate) const GLOW_DRIFT_RATIO: f32 = 0.08;
pub(crate) const GLOW_PHASE_SPEED: f32 = 0.25;

/// Ellipse coordinates and radii are fractions of the background's width/height.
pub(crate) struct Glow {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) radius_x: f32,
    pub(crate) radius_y: f32,
    pub(crate) opacity: f32,
}

pub(crate) const GLOWS: [Glow; 3] = [
    Glow {
        x: 0.18,
        y: 0.22,
        radius_x: 0.88,
        radius_y: 0.78,
        opacity: 0.90,
    },
    Glow {
        x: 0.86,
        y: 0.30,
        radius_x: 0.84,
        radius_y: 0.82,
        opacity: 0.88,
    },
    Glow {
        x: 0.48,
        y: 0.90,
        radius_x: 0.92,
        radius_y: 0.86,
        opacity: 0.90,
    },
];

pub(crate) fn colors(palette: &[Color; 4]) -> [Color; 3] {
    [palette[0], palette[1], palette[2].lerp(palette[3], 0.5)].map(pastel)
}

pub(crate) fn base(colors: &[Color; 3]) -> Color {
    Color {
        r: (colors[0].r + colors[1].r + colors[2].r) / 3.0,
        g: (colors[0].g + colors[1].g + colors[2].g) / 3.0,
        b: (colors[0].b + colors[1].b + colors[2].b) / 3.0,
        a: 1.0,
    }
}

fn pastel(color: Color) -> Color {
    let (hue, saturation, lightness) = hsl(color);
    let chroma = color.r.max(color.g).max(color.b) - color.r.min(color.g).min(color.b);
    let saturation = if chroma <= NEUTRAL_CHROMA {
        0.0
    } else {
        saturation.clamp(SATURATION_MIN, SATURATION_MAX)
    };
    from_hsl(
        hue,
        saturation,
        LIGHTNESS_MIN + lightness.clamp(0.0, 1.0) * (LIGHTNESS_MAX - LIGHTNESS_MIN),
    )
}

/// Theme-aware color at the cover's fade edge for the ReCover preset.
/// The dark endpoint preserves the cover hue while reducing luminance; the light endpoint
/// uses the same readable pastel transform as Classic's light artwork background.
pub(crate) fn recover_fade_target(primary: Color, is_light: bool) -> Color {
    if is_light {
        return pastel(primary);
    }
    let (hue, saturation, lightness) = hsl(primary);
    let chroma = primary.r.max(primary.g).max(primary.b) - primary.r.min(primary.g).min(primary.b);
    let saturation = if chroma <= NEUTRAL_CHROMA {
        0.0
    } else {
        saturation.min(RECOVER_DARK_FADE_SATURATION_MAX)
    };
    let mapped_lightness = RECOVER_DARK_FADE_LIGHTNESS_MIN
        + lightness.clamp(0.0, 1.0)
            * (RECOVER_DARK_FADE_LIGHTNESS_MAX - RECOVER_DARK_FADE_LIGHTNESS_MIN);
    from_hsl(hue, saturation, mapped_lightness)
}

fn hsl(color: Color) -> (f32, f32, f32) {
    let maximum = color.r.max(color.g).max(color.b);
    let minimum = color.r.min(color.g).min(color.b);
    let chroma = maximum - minimum;
    let lightness = (maximum + minimum) * 0.5;
    if chroma <= f32::EPSILON {
        return (0.0, 0.0, lightness);
    }
    let saturation = chroma / (1.0 - (2.0 * lightness - 1.0).abs()).max(f32::EPSILON);
    let hue = if maximum == color.r {
        ((color.g - color.b) / chroma).rem_euclid(6.0)
    } else if maximum == color.g {
        (color.b - color.r) / chroma + 2.0
    } else {
        (color.r - color.g) / chroma + 4.0
    };
    (hue, saturation, lightness)
}

fn from_hsl(hue: f32, saturation: f32, lightness: f32) -> Color {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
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
    Color {
        r: r + offset,
        g: g + offset,
        b: b + offset,
        a: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    fn cover_palette(rgb: [u8; 3]) -> [Color; 4] {
        let mut pixels = Vec::with_capacity(32 * 32 * 4);
        for _ in 0..32 * 32 {
            pixels.extend_from_slice(&[rgb[2], rgb[1], rgb[0], 255]);
        }
        super::super::extract_quadrant_palette(&pixels, 32, 32)
    }

    /// Same opaque-base/source-over radial composition as the Direct2D drawing path.
    fn sample(colors: &[Color; 3], x: f32, y: f32) -> Color {
        let mut result = base(colors);
        for (color, glow) in colors.iter().zip(GLOWS) {
            let distance = (((x - glow.x) / glow.radius_x).powi(2)
                + ((y - glow.y) / glow.radius_y).powi(2))
            .sqrt();
            let alpha = glow.opacity * (1.0 - distance).clamp(0.0, 1.0);
            result = color.with_alpha(alpha).over(result);
        }
        result
    }

    fn mean_background(colors: &[Color; 3]) -> Color {
        let mut sum = Color::rgb(0, 0, 0);
        for y in 0..32 {
            for x in 0..32 {
                let pixel = sample(colors, (x as f32 + 0.5) / 32.0, (y as f32 + 0.5) / 32.0);
                sum.r += pixel.r / 1024.0;
                sum.g += pixel.g / 1024.0;
                sum.b += pixel.b / 1024.0;
            }
        }
        sum
    }

    #[test]
    fn red_and_blue_covers_keep_distinct_average_background_hues() {
        let red = mean_background(&colors(&cover_palette([235, 25, 30])));
        let blue = mean_background(&colors(&cover_palette([25, 40, 235])));
        let separation = (hsl(red).0 - hsl(blue).0).abs() * 60.0;
        let separation = separation.min(360.0 - separation);
        assert!(
            separation > 90.0,
            "red/blue hue separation: {separation} degrees"
        );
    }

    #[test]
    fn grayscale_covers_stay_neutral() {
        for gray in [0, 32, 128, 224, 255] {
            for color in colors(&cover_palette([gray, gray, gray])) {
                assert!((color.r - color.g).abs() < 0.00001);
                assert!((color.g - color.b).abs() < 0.00001);
            }
        }
    }

    #[test]
    fn pastel_bounds_and_body_text_contrast_cover_the_color_gamut() {
        let theme = Theme::light();
        let steps = [0, 32, 64, 96, 128, 160, 192, 224, 255];
        for r in steps {
            for g in steps {
                for b in steps {
                    let color = pastel(Color::rgb(r, g, b));
                    let (_, saturation, lightness) = hsl(color);
                    assert!(lightness >= LIGHTNESS_MIN - 0.00001);
                    assert!(lightness <= LIGHTNESS_MAX + 0.00001);
                    assert!(saturation <= SATURATION_MAX + 0.00001);
                    assert!(saturation < 0.00001 || saturation >= SATURATION_MIN - 0.00001);
                    for text in [theme.text_primary, theme.text_secondary] {
                        assert!(
                            text.contrast_ratio_over(color) >= 4.5,
                            "{r}/{g}/{b}: {}",
                            text.contrast_ratio_over(color)
                        );
                    }
                }
            }
        }
        // Every pastel RGB channel is bounded below. Source-over gradients and the regional
        // average are convex combinations, so this darkest corner bounds every final pixel.
        let darkest_channel = LIGHTNESS_MIN - (1.0 - LIGHTNESS_MIN) * SATURATION_MAX;
        let darkest = Color {
            r: darkest_channel,
            g: darkest_channel,
            b: darkest_channel,
            a: 1.0,
        };
        assert!(theme.text_secondary.contrast_ratio_over(darkest) >= 4.5);
    }

    #[test]
    fn regional_gradient_preserves_three_independent_cover_colors() {
        let palette = [
            Color::rgb(220, 35, 35),
            Color::rgb(35, 75, 220),
            Color::rgb(30, 175, 65),
            Color::rgb(45, 210, 90),
        ];
        let regional = colors(&palette);
        assert!((hsl(regional[0]).0 - hsl(regional[1]).0).abs() > 1.0);
        assert!((hsl(regional[1]).0 - hsl(regional[2]).0).abs() > 1.0);
        let left = sample(&regional, 0.05, 0.10);
        let right = sample(&regional, 0.95, 0.10);
        assert!((left.r - right.r).abs() + (left.b - right.b).abs() > 0.03);
        let theme = Theme::light();
        for y in 0..33 {
            for x in 0..33 {
                let color = sample(&regional, x as f32 / 32.0, y as f32 / 32.0);
                assert!(theme.text_primary.contrast_ratio_over(color) >= 4.5);
                assert!(theme.text_secondary.contrast_ratio_over(color) >= 4.5);
            }
        }
    }

    #[test]
    fn recover_fade_target_tracks_cover_hue_and_respects_theme_contrast() {
        let primary = Color::rgb(226, 54, 80);
        let dark = recover_fade_target(primary, false);
        let light = recover_fade_target(primary, true);
        let (primary_hue, _, _) = hsl(primary);
        let (dark_hue, dark_saturation, dark_lightness) = hsl(dark);
        let (_, _, lightness) = hsl(light);
        assert!((primary_hue - dark_hue).abs() < 0.0001);
        assert!(dark_saturation <= RECOVER_DARK_FADE_SATURATION_MAX);
        assert!(
            (RECOVER_DARK_FADE_LIGHTNESS_MIN..=RECOVER_DARK_FADE_LIGHTNESS_MAX)
                .contains(&dark_lightness)
        );
        assert!(dark.relative_luminance() < primary.relative_luminance());
        assert!((LIGHTNESS_MIN..=LIGHTNESS_MAX).contains(&lightness));
        assert!(Theme::light().text_secondary.contrast_ratio_over(light) >= 4.5);
    }
}
