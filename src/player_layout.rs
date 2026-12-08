//! Playback-page parameters shared by Classic and CompactRight.
//! Missing JSON fields, including nested fields, retain the existing Classic values.

mod geometry;
pub use geometry::PlayerGeometry;

use serde::{Deserialize, Deserializer, Serialize};
use std::sync::OnceLock;

pub const CLASSIC_JSON: &str = include_str!("../assets/presets/player/classic.json");
pub const COMPACT_RIGHT_JSON: &str = include_str!("../assets/presets/player/compact_right.json");
pub const RECOVER_JSON: &str = include_str!("../assets/presets/player/recover.json");

pub const COMPACT_RIGHT_MIN_WIDTH: f32 = 900.0;
pub const COMPACT_RIGHT_ACTIVE_LINE_ANCHOR: f32 = 0.55;
pub const COMPACT_RIGHT_BLUR_PER_LINE: f32 = 1.2;
pub const COMPACT_RIGHT_BLUR_MAX: f32 = 6.0;
pub const COMPACT_RIGHT_OPACITY_PER_LINE: f32 = 0.18;
pub const COMPACT_RIGHT_OPACITY_MIN: f32 = 0.25;
pub const COMPACT_RIGHT_PAST_BLUR_MULTIPLIER: f32 = 1.3;
pub const COMPACT_RIGHT_PAST_OPACITY_MULTIPLIER: f32 = 0.85;
pub const RECOVER_CONTROLS_IDLE_SECS: f32 = 2.5;
pub const RECOVER_CONTROLS_FADE_SECS: f32 = 0.20;
pub const RECOVER_BLUR_MAX: f32 = 2.0;
pub const RECOVER_LYRIC_FONT_SCALE: f32 = 0.60;
pub const RECOVER_COVER_FADE_START_RATIO: f32 = 0.72;
pub const RECOVER_TAG_X_RATIO: f32 = 0.04;
pub const RECOVER_TAG_Y_RATIO: f32 = 0.115;
pub const RECOVER_METADATA_X_RATIO: f32 = 0.063;
pub const RECOVER_METADATA_Y_RATIO: f32 = 0.67;
pub const RECOVER_METADATA_WIDTH_RATIO: f32 = 0.34;
pub const RECOVER_CONTROL_BOTTOM_OFFSET: f32 = 148.0;
pub const RECOVER_CONTROL_BACKDROP_HEIGHT: f32 = 260.0;
pub const RECOVER_TAG_PAD_X: f32 = 10.0;
pub const RECOVER_TAG_PAD_Y: f32 = 7.0;
pub const RECOVER_TAG_MAX_TEXT_WIDTH: f32 = 280.0;
pub const RECOVER_CONTROL_HEIGHT: f32 = 88.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutPreset {
    CompactRight,
    ReCover,
    #[default]
    #[serde(other)]
    Classic,
}

impl LayoutPreset {
    pub const fn available() -> &'static [Self] {
        &[Self::Classic, Self::CompactRight, Self::ReCover]
    }

    /// Unimplemented preset identifiers retain their persisted identity but render Classic.
    pub const fn effective(self) -> Self {
        match self {
            Self::CompactRight => Self::CompactRight,
            Self::ReCover => Self::ReCover,
            Self::Classic => Self::Classic,
        }
    }

    /// Responsive fallback does not rewrite the user's selected preset.
    pub fn effective_for_width(self, width: f32) -> Self {
        if self.effective() == Self::CompactRight && width < COMPACT_RIGHT_MIN_WIDTH {
            Self::Classic
        } else {
            self.effective()
        }
    }

    pub fn layout(self) -> &'static PlayerLayout {
        match self.effective() {
            Self::CompactRight => PlayerLayout::compact_right(),
            Self::ReCover => PlayerLayout::recover(),
            _ => PlayerLayout::classic(),
        }
    }

    pub fn layout_for_width(self, width: f32) -> &'static PlayerLayout {
        self.layout().for_viewport_width(width)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverMode {
    #[default]
    Card,
    FullBleedLeft,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleMode {
    #[default]
    BelowLeft,
    BelowCenter,
    OverlayTopLeftChip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlsMode {
    #[default]
    UnderCover,
    BottomBar,
    AutoHide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricAlign {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundMode {
    /// Retains the existing album-colour mesh and its existing blur preference.
    #[default]
    ColorTint,
    CoverBlur,
    CoverBlurFade,
}

/// An optional analytical curve avoids truncating distant rows to the Classic table.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinearDistanceCurve {
    pub start: f32,
    pub step: f32,
    pub min: f32,
    pub max: f32,
}

/// Classic uses discrete rows 0, 1, 2, 3 and >=4; other layouts may use a linear curve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DistanceCurve {
    pub values: [f32; 5],
    pub past_multiplier: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear: Option<LinearDistanceCurve>,
}

impl DistanceCurve {
    pub const fn classic_blur() -> Self {
        Self {
            values: [1.35, 1.85, 3.15, 4.45, 5.65],
            past_multiplier: 1.0,
            linear: None,
        }
    }
    pub const fn classic_opacity() -> Self {
        Self {
            values: [0.46, 0.34, 0.26, 0.20, 0.14],
            past_multiplier: 1.0,
            linear: None,
        }
    }
    pub fn sample(&self, distance: usize) -> f32 {
        if let Some(curve) = self.linear {
            (curve.start + (distance as f32) * curve.step).clamp(curve.min, curve.max)
        } else {
            self.values[distance.min(4)]
        }
    }
    pub fn evaluate(&self, distance: usize, is_past: bool) -> f32 {
        let value = self.sample(distance);
        if is_past {
            value * self.past_multiplier
        } else {
            value
        }
    }
}

// The same shape has two different Classic baselines. Merge partial objects at
// the containing field, rather than accidentally giving opacity blur defaults.
#[derive(Default, Deserialize)]
struct PartialDistanceCurve {
    values: Option<[f32; 5]>,
    past_multiplier: Option<f32>,
    linear: Option<LinearDistanceCurve>,
}
fn deserialize_curve<'de, D: Deserializer<'de>>(
    deserializer: D,
    mut baseline: DistanceCurve,
) -> Result<DistanceCurve, D::Error> {
    let partial = PartialDistanceCurve::deserialize(deserializer)?;
    if let Some(values) = partial.values {
        baseline.values = values;
    }
    if let Some(multiplier) = partial.past_multiplier {
        baseline.past_multiplier = multiplier;
    }
    if let Some(linear) = partial.linear {
        baseline.linear = Some(linear);
    }
    Ok(baseline)
}
fn deserialize_blur<'de, D: Deserializer<'de>>(d: D) -> Result<DistanceCurve, D::Error> {
    deserialize_curve(d, DistanceCurve::classic_blur())
}
fn deserialize_opacity<'de, D: Deserializer<'de>>(d: D) -> Result<DistanceCurve, D::Error> {
    deserialize_curve(d, DistanceCurve::classic_opacity())
}

/// Zero means retain the existing spring response, with no added time delay.
/// Nonzero overrides are reserved for a later visual-layout phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PastLineTransition {
    pub secs: f32,
    pub delay: f32,
}

/// Neutral modifiers over the existing per-word dynamic glow profile.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WordGlow {
    /// Local DIP displacement, independent of the existing character lift.
    pub offset: [f32; 2],
    pub opacity: f32,
    pub blur: f32,
    pub apply_to_unsung: bool,
}
impl Default for WordGlow {
    fn default() -> Self {
        Self {
            offset: [0.0, 0.0],
            opacity: 1.0,
            blur: 1.0,
            apply_to_unsung: false,
        }
    }
}

/// Reserved Record parameters; the Classic card renderer never consumes them.
/// Zero size/offset/shadow values carry no invented Record appearance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordLayout {
    pub spin_secs: f32,
    pub spin_when_paused: bool,
    pub brightness: f32,
    pub size_vh: f32,
    pub offset_vh: f32,
    pub shadow: f32,
    pub shadow_blur: f32,
}
impl Default for RecordLayout {
    fn default() -> Self {
        Self {
            spin_secs: 0.0,
            spin_when_paused: false,
            brightness: 1.0,
            size_vh: 0.0,
            offset_vh: 0.0,
            shadow: 0.0,
            shadow_blur: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CoverShape {
    #[default]
    Card,
    Record(RecordLayout),
}

impl<'de> Deserialize<'de> for CoverShape {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Kind {
            #[default]
            Card,
            Record,
        }
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Shape {
            kind: Kind,
            #[serde(flatten)]
            record: RecordLayout,
        }
        let shape = Shape::deserialize(deserializer)?;
        Ok(match shape.kind {
            Kind::Card => Self::Card,
            Kind::Record => Self::Record(shape.record),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerLayout {
    pub description: String,
    /// Minimum logical viewport width; below it the existing Classic layout is used.
    pub min_viewport_width: f32,
    /// Keep Classic's light-theme readability adjustment; analytical presets use their exact curve.
    pub use_theme_inactive_opacity: bool,
    pub cover_mode: CoverMode,
    pub cover_shape: CoverShape,
    pub cover_width_ratio: f32,
    pub cover_corner_radius: f32,
    pub title_mode: TitleMode,
    pub controls_mode: ControlsMode,
    pub lyric_align: LyricAlign,
    pub lyric_x_start_ratio: f32,
    pub lyric_font_scale: f32,
    pub lyric_font_weight: u16,
    pub active_line_anchor: f32,
    #[serde(
        default = "DistanceCurve::classic_blur",
        deserialize_with = "deserialize_blur"
    )]
    pub blur_by_distance: DistanceCurve,
    #[serde(
        default = "DistanceCurve::classic_opacity",
        deserialize_with = "deserialize_opacity"
    )]
    pub opacity_by_distance: DistanceCurve,
    pub past_line_opacity_transition: PastLineTransition,
    pub past_line_blur_transition: PastLineTransition,
    pub word_glow: WordGlow,
    pub background_mode: BackgroundMode,
    pub geometry: PlayerGeometry,
}

impl Default for PlayerLayout {
    fn default() -> Self {
        Self {
            description: "原版双栏封面与歌词布局".into(),
            min_viewport_width: 0.0,
            use_theme_inactive_opacity: true,
            cover_mode: CoverMode::Card,
            cover_shape: CoverShape::Card,
            cover_width_ratio: 0.46,
            cover_corner_radius: 16.0,
            title_mode: TitleMode::BelowLeft,
            controls_mode: ControlsMode::UnderCover,
            lyric_align: LyricAlign::Left,
            lyric_x_start_ratio: 0.46,
            lyric_font_scale: 1.0,
            lyric_font_weight: 700,
            active_line_anchor: 0.24,
            blur_by_distance: DistanceCurve::classic_blur(),
            opacity_by_distance: DistanceCurve::classic_opacity(),
            past_line_opacity_transition: PastLineTransition::default(),
            past_line_blur_transition: PastLineTransition::default(),
            word_glow: WordGlow::default(),
            background_mode: BackgroundMode::ColorTint,
            geometry: PlayerGeometry::default(),
        }
    }
}
impl PlayerLayout {
    pub fn for_viewport_width(&'static self, width: f32) -> &'static Self {
        if width < self.min_viewport_width {
            Self::classic()
        } else {
            self
        }
    }

    pub fn compact_right() -> &'static Self {
        static COMPACT_RIGHT: OnceLock<PlayerLayout> = OnceLock::new();
        COMPACT_RIGHT.get_or_init(|| {
            serde_json::from_str(COMPACT_RIGHT_JSON).expect("embedded CompactRight layout")
        })
    }

    pub fn recover() -> &'static Self {
        static RECOVER: OnceLock<PlayerLayout> = OnceLock::new();
        RECOVER.get_or_init(|| serde_json::from_str(RECOVER_JSON).expect("embedded ReCover layout"))
    }

    /// Alias used by UI code that spells the preset name as two words.
    pub fn re_cover() -> &'static Self {
        Self::recover()
    }

    pub fn classic() -> &'static Self {
        static CLASSIC: OnceLock<PlayerLayout> = OnceLock::new();
        CLASSIC.get_or_init(|| serde_json::from_str(CLASSIC_JSON).expect("embedded Classic layout"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_classic_and_every_missing_field_preserve_legacy_defaults() {
        let classic = PlayerLayout::classic();
        assert_eq!(classic, &PlayerLayout::default());
        assert_eq!(
            serde_json::from_str::<PlayerLayout>("{}").unwrap(),
            *classic
        );
        assert_eq!(serde_json::from_str::<PlayerLayout>(
            r#"{"cover_shape":{},"blur_by_distance":{},"opacity_by_distance":{},"word_glow":{},"past_line_blur_transition":{},"past_line_opacity_transition":{},"geometry":{}}"#
        ).unwrap(), *classic);
        assert_eq!(
            serde_json::from_str::<PlayerLayout>(&serde_json::to_string(classic).unwrap()).unwrap(),
            *classic
        );
    }

    #[test]
    fn partial_curves_and_record_parameters_deserialize_independently() {
        let layout: PlayerLayout = serde_json::from_str(
            r#"{
            "opacity_by_distance": {"past_multiplier":0.5},
            "blur_by_distance": {"past_multiplier":1.2},
            "word_glow": {"apply_to_unsung":true},
            "past_line_opacity_transition": {"delay":0.4},
            "cover_shape": {"kind":"record","spin_secs":20.0}
        }"#,
        )
        .unwrap();
        assert_eq!(
            layout.opacity_by_distance.values,
            DistanceCurve::classic_opacity().values
        );
        assert_eq!(
            layout.blur_by_distance.values,
            DistanceCurve::classic_blur().values
        );
        assert_eq!(layout.opacity_by_distance.evaluate(99, true), 0.14 * 0.5);
        assert_eq!(layout.blur_by_distance.sample(99), 5.65);
        assert_eq!(layout.word_glow.opacity, 1.0);
        assert_eq!(layout.past_line_opacity_transition.secs, 0.0);
        assert_eq!(
            layout.cover_shape,
            CoverShape::Record(RecordLayout {
                spin_secs: 20.0,
                ..RecordLayout::default()
            })
        );
    }

    #[test]
    fn all_layout_presets_are_available_and_recover_is_loaded() {
        assert_eq!(
            LayoutPreset::available(),
            &[LayoutPreset::Classic, LayoutPreset::CompactRight, LayoutPreset::ReCover]
        );
        assert_eq!(
            LayoutPreset::CompactRight.effective(),
            LayoutPreset::CompactRight
        );
        assert!(std::ptr::eq(
            LayoutPreset::CompactRight.layout(),
            PlayerLayout::compact_right()
        ));
        assert_eq!(LayoutPreset::ReCover.effective(), LayoutPreset::ReCover);
        assert!(std::ptr::eq(
            LayoutPreset::ReCover.layout(),
            PlayerLayout::recover()
        ));
        for preset in [
            LayoutPreset::Classic,
            LayoutPreset::CompactRight,
            LayoutPreset::ReCover,
        ] {
            assert_eq!(
                serde_json::from_str::<LayoutPreset>(&serde_json::to_string(&preset).unwrap())
                    .unwrap(),
                preset
            );
        }
        assert_eq!(
            serde_json::from_str::<LayoutPreset>("\"unknown_future_preset\"").unwrap(),
            LayoutPreset::Classic
        );
    }

    #[test]
    fn recover_matches_requested_geometry_and_readability_parameters() {
        let layout = LayoutPreset::ReCover.layout();
        assert_eq!(layout.cover_mode, CoverMode::FullBleedLeft);
        assert_eq!(layout.cover_width_ratio, 0.55);
        assert_eq!(layout.cover_corner_radius, 0.0);
        assert_eq!(layout.title_mode, TitleMode::BelowLeft);
        assert_eq!(layout.controls_mode, ControlsMode::AutoHide);
        assert_eq!(layout.lyric_align, LyricAlign::Left);
        assert_eq!(layout.lyric_x_start_ratio, 0.61);
        assert_eq!(layout.active_line_anchor, 0.26);
        assert_eq!(layout.lyric_font_scale, RECOVER_LYRIC_FONT_SCALE);
        assert_eq!(layout.blur_by_distance.sample(99), 0.0);
        assert_eq!(layout.opacity_by_distance.sample(99), 1.0);
        assert_eq!(layout.past_line_opacity_transition.secs, 0.22);
        assert_eq!(layout.past_line_opacity_transition.delay, 0.12);
        assert_eq!(layout.past_line_blur_transition.secs, 0.22);
        assert_eq!(layout.past_line_blur_transition.delay, 0.12);
        assert!(layout.description.contains("全幅封面"));
        assert_eq!(layout.background_mode, BackgroundMode::CoverBlurFade);
    }

    #[test]
    fn compact_right_responsive_fallback_does_not_change_selection() {
        let selected = LayoutPreset::CompactRight;
        for width in [0.0, 640.0, 899.99] {
            assert_eq!(selected.effective_for_width(width), LayoutPreset::Classic);
            assert!(std::ptr::eq(
                selected.layout_for_width(width),
                PlayerLayout::classic()
            ));
        }
        for width in [900.0, 1200.0, 3840.0] {
            assert_eq!(selected.effective_for_width(width), selected);
            assert!(std::ptr::eq(
                selected.layout_for_width(width),
                PlayerLayout::compact_right()
            ));
        }
        let saved = serde_json::to_string(&selected).unwrap();
        assert_eq!(saved, "\"compact_right\"");
        assert_eq!(
            serde_json::from_str::<LayoutPreset>(&saved).unwrap(),
            selected
        );
        assert!(std::ptr::eq(
            selected.layout(),
            PlayerLayout::compact_right()
        ));
    }

    #[test]
    fn compact_right_curves_follow_the_requested_formula_beyond_four_lines() {
        let layout = PlayerLayout::compact_right();
        assert_eq!(layout.active_line_anchor, COMPACT_RIGHT_ACTIVE_LINE_ANCHOR);
        assert_eq!(layout.min_viewport_width, COMPACT_RIGHT_MIN_WIDTH);
        assert_eq!(layout.title_mode, TitleMode::BelowCenter);
        assert_eq!(layout.controls_mode, ControlsMode::BottomBar);
        assert_eq!(layout.lyric_align, LyricAlign::Right);
        assert_eq!(layout.background_mode, BackgroundMode::CoverBlur);
        assert!(!layout.use_theme_inactive_opacity);
        let blur = layout.blur_by_distance;
        let opacity = layout.opacity_by_distance;
        for distance in 0..=12 {
            let expected_blur =
                ((distance as f32) * COMPACT_RIGHT_BLUR_PER_LINE).min(COMPACT_RIGHT_BLUR_MAX);
            let expected_opacity = (1.0 - (distance as f32) * COMPACT_RIGHT_OPACITY_PER_LINE)
                .max(COMPACT_RIGHT_OPACITY_MIN);
            assert_eq!(blur.sample(distance).to_bits(), expected_blur.to_bits());
            assert_eq!(
                opacity.sample(distance).to_bits(),
                expected_opacity.to_bits()
            );
            assert_eq!(
                blur.evaluate(distance, true).to_bits(),
                (expected_blur * COMPACT_RIGHT_PAST_BLUR_MULTIPLIER).to_bits()
            );
            assert_eq!(
                opacity.evaluate(distance, true).to_bits(),
                (expected_opacity * COMPACT_RIGHT_PAST_OPACITY_MULTIPLIER).to_bits()
            );
        }
        assert_eq!(blur.sample(99), COMPACT_RIGHT_BLUR_MAX);
        assert_eq!(opacity.sample(99), COMPACT_RIGHT_OPACITY_MIN);
        let restored: PlayerLayout =
            serde_json::from_str(&serde_json::to_string(layout).unwrap()).unwrap();
        assert_eq!(restored, *layout);
    }
}
