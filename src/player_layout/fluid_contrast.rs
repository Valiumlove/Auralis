//! Fluid-only text alpha treatment for a 60% white overlay.
//! Apply to semantic opacity before edge, column, and entrance fades. Blur and
//! antialiasing do not change the opaque glyph-interior contrast calculation.

/// A retained 0.82 opacity floor yields at least 4.55:1 for the light primary
/// ink (26,26,31) against the darkest allowed default mesh pixel (.60,.60,.60).
/// The affine map preserves the complete order of the original opacity tiers.
/// Zero remains absent; visibility animation must multiply the result afterwards.
pub fn fluid_light_alpha(alpha: f32) -> f32 {
    if alpha <= 0.0 || !alpha.is_finite() { 0.0 }
    else { 0.82 + 0.18 * alpha.clamp(0.0, 1.0) }
}

/// Original Fluid light main tiers are [1,.55,.40,.30,.22]; secondary text
/// uses 70% of the corresponding semantic alpha before contrast adjustment.
pub fn fluid_light_distance_alpha(distance: usize, secondary: bool) -> f32 {
    let semantic = [1.0, 0.55, 0.40, 0.30, 0.22][distance.min(4)];
    fluid_light_alpha(semantic * if secondary { 0.70 } else { 1.0 })
}

/// White Fluid text remains readable over the dark mesh's luminance bound.
/// Apply before visibility/edge fades; small semantic differences retain order.
pub fn fluid_dark_alpha(alpha: f32) -> f32 {
    if alpha <= 0.0 || !alpha.is_finite() { 0.0 }
    else { 0.96 + 0.04 * alpha.clamp(0.0, 1.0) }
}

pub fn fluid_dark_distance_alpha(distance: usize, secondary: bool) -> f32 {
    let semantic = [1.0, 0.55, 0.40, 0.30, 0.22][distance.min(4)];
    fluid_dark_alpha(semantic * if secondary { 0.70 } else { 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Color, Theme};

    fn gray(value: f32) -> Color {
        Color { r: value, g: value, b: value, a: 1.0 }
    }

    #[test]
    fn all_visible_fluid_light_tiers_meet_aa_and_keep_distance_order() {
        let ink = Theme::light().text_primary;
        for secondary in [false, true] {
            let mut previous = 1.01;
            for distance in 0..5 {
                let alpha = fluid_light_distance_alpha(distance, secondary);
                assert!(alpha < previous);
                previous = alpha;
                // 60% white source-over is a per-channel lower bound for any
                // source cover. Probe colored corners and intermediate pixels.
                for r in [0.60, 0.70, 0.80, 0.90, 1.0] {
                    for g in [0.60, 0.70, 0.80, 0.90, 1.0] {
                        for b in [0.60, 0.70, 0.80, 0.90, 1.0] {
                            let bg = Color { r, g, b, a: 1.0 };
                            assert!(ink.with_alpha(alpha).contrast_ratio_over(bg) >= 4.5);
                        }
                    }
                }
            }
        }
        assert!(ink.with_alpha(0.82).contrast_ratio_over(gray(0.60)) >= 4.5);
        assert_eq!(fluid_light_alpha(0.0), 0.0);
        assert_eq!(fluid_light_alpha(f32::NAN), 0.0);
        assert_eq!(fluid_light_alpha(1.0), 1.0);
        // Selected queue overlays can reduce the background to .50. The queue
        // uses neutral black ink, preserving small-text contrast on that veil.
        assert!(Color::rgb(0, 0, 0).with_alpha(fluid_light_alpha(0.60))
            .contrast_ratio_over(gray(0.50)) >= 4.5);
    }

    #[test]
    fn all_visible_fluid_dark_tiers_meet_aa_over_luminance_bound() {
        let ink = Color::rgb(255, 255, 255);
        for secondary in [false, true] {
            let mut previous = 1.01;
            for distance in 0..5 {
                let alpha = fluid_dark_distance_alpha(distance, secondary);
                assert!(alpha < previous);
                previous = alpha;
                for r in 0..=20 { for g in 0..=20 { for b in 0..=20 {
                    let bg = Color { r: r as f32 / 20.0, g: g as f32 / 20.0, b: b as f32 / 20.0, a: 1.0 };
                    if bg.relative_luminance() <= 0.15 {
                        assert!(ink.with_alpha(alpha).contrast_ratio_over(bg) >= 4.5);
                    }
                }}}
            }
        }
        assert_eq!(fluid_dark_alpha(0.0), 0.0);
        assert_eq!(fluid_dark_alpha(f32::NAN), 0.0);
    }

    #[test]
    fn report_composited_contrast_for_old_and_new_fluid_light_tiers() {
        let ink = Theme::light().text_primary;
        // Classic light source has HSL L >= .88, S <= .55. Hence every
        // pastel channel >= L-(1-L)*S = .814, preserved by convex blending.
        let old_bound = gray(0.88 - (1.0 - 0.88) * 0.55);
        let new_bound = gray(0.60);
        println!("tier | old alpha | old white contrast | old pastel-bound contrast | new main alpha/contrast | new secondary alpha/contrast");
        for (distance, old_alpha) in [1.0, 0.55, 0.40, 0.30, 0.22].into_iter().enumerate() {
            let main = fluid_light_distance_alpha(distance, false);
            let secondary = fluid_light_distance_alpha(distance, true);
            println!("{distance} | {old_alpha:.3} | {:.3} | {:.3} | {main:.5}/{:.3} | {secondary:.5}/{:.3}",
                ink.with_alpha(old_alpha).contrast_ratio_over(gray(1.0)),
                ink.with_alpha(old_alpha).contrast_ratio_over(old_bound),
                ink.with_alpha(main).contrast_ratio_over(new_bound),
                ink.with_alpha(secondary).contrast_ratio_over(new_bound));
        }
        // 60% white limits opaque-ink contrast. Strict unchanged numerical
        // contrast for active rows cannot follow from an alpha adjustment alone.
        assert!(ink.contrast_ratio_over(new_bound) < ink.contrast_ratio_over(old_bound));
    }
}
