//! Playback-page parameters shared by Classic, ReCover, and Fluid.
//! Missing JSON fields, including nested fields, retain the existing Classic values.

mod geometry;
pub use geometry::PlayerGeometry;
mod fluid_contrast;
pub use fluid_contrast::{fluid_dark_alpha, fluid_dark_distance_alpha, fluid_light_alpha, fluid_light_distance_alpha};

use serde::{Deserialize, Deserializer, Serialize};
use std::sync::OnceLock;

pub const CLASSIC_JSON: &str = include_str!("../assets/presets/player/classic.json");
pub const RECOVER_JSON: &str = include_str!("../assets/presets/player/recover.json");
pub const FLUID_JSON: &str = include_str!("../assets/presets/player/fluid.json");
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
pub const FLUID_COVER_X_RATIO: f32 = 0.10;
pub const FLUID_COVER_Y_RATIO: f32 = 0.11;
pub const FLUID_COVER_HEIGHT_RATIO: f32 = 0.74;
pub const FLUID_COVER_CORNER_RATIO: f32 = 0.04;
pub const FLUID_LYRIC_COLUMN_WIDTH_RATIO: f32 = 0.39;
pub const FLUID_LYRIC_FONT_HEIGHT_RATIO: f32 = 0.052;
pub const FLUID_LYRIC_EDGE_FADE_HEIGHT_RATIO: f32 = 0.12;
pub const FLUID_CONTROLS_IDLE_SECS: f32 = 2.5;
pub const FLUID_TITLE_HEIGHT_RATIO: f32 = 0.024;
pub const FLUID_ARTIST_HEIGHT_RATIO: f32 = 0.018;
pub const FLUID_METADATA_GAP_RATIO: f32 = 0.012;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutPreset {
    ReCover,
    #[serde(alias = "compact_right")]
    Fluid,
    #[default]
    #[serde(other)]
    Classic,
}

impl LayoutPreset {
    pub const fn available() -> &'static [Self] {
        &[Self::Classic, Self::ReCover, Self::Fluid]
    }

    /// Older and unknown preset identifiers deserialize as Classic.
    pub const fn effective(self) -> Self {
        match self {
            Self::ReCover => Self::ReCover,
            Self::Fluid => Self::Fluid,
            Self::Classic => Self::Classic,
        }
    }

    pub fn layout(self) -> &'static PlayerLayout {
        match self.effective() {
            Self::ReCover => PlayerLayout::recover(),
            Self::Fluid => PlayerLayout::fluid(),
            _ => PlayerLayout::classic(),
        }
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
    OverlayTopLeftChip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlsMode {
    #[default]
    UnderCover,
    AutoHide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricAlign {
    #[default]
    Left,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundMode {
    /// Retains the existing album-colour mesh and its existing blur preference.
    #[default]
    ColorTint,
    CoverBlurFade,
    /// Album-derived, low-resolution animated background, consumed only by Fluid.
    FluidMesh,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidMode {
    #[default]
    Layers,
    Blobs,
}

/// Constant theme treatment; independent of audio levels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FluidOverlay {
    pub mix: [f32; 3],
    pub opacity: f32,
    pub brightness: f32,
}
impl Default for FluidOverlay {
    fn default() -> Self {
        Self { mix: [0.0; 3], opacity: 0.10, brightness: 1.0 }
    }
}
impl FluidOverlay {
    pub const fn light() -> Self {
        Self { mix: [1.0; 3], opacity: 0.60, brightness: 1.0 }
    }
}
fn deserialize_light_overlay<'de, D: Deserializer<'de>>(d: D) -> Result<FluidOverlay, D::Error> {
    #[derive(Deserialize)]
    struct PartialOverlay {
        mix: Option<[f32; 3]>,
        opacity: Option<f32>,
        brightness: Option<f32>,
    }
    let partial = PartialOverlay::deserialize(d)?;
    let baseline = FluidOverlay::light();
    Ok(FluidOverlay {
        mix: partial.mix.unwrap_or(baseline.mix),
        opacity: partial.opacity.unwrap_or(baseline.opacity),
        brightness: partial.brightness.unwrap_or(baseline.brightness),
    })
}

/// Local treatment of the active lyric and translation in dark Fluid only.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FluidDarkLyrics {
    /// Fraction of the corresponding line's font size.
    pub shadow_radius_ratio: f32,
    pub shadow_opacity: f32,
}
impl Default for FluidDarkLyrics {
    fn default() -> Self {
        Self {
            shadow_radius_ratio: 0.20,
            shadow_opacity: 0.30,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FluidMeshConfig {
    pub fluid_mode: FluidMode,
    /// The disabled tier retains the current static mesh without animation.
    pub enabled: bool,
    pub layer_count: u8,
    /// Width of the cached cover source before Gaussian blur.
    pub base_width: u32,
    /// Gaussian sigma as a fraction of base_width (128 * 0.04 = 5.12px).
    pub blur_sigma_ratio: f32,
    /// Relative to a cover image scaled to fill the viewport.
    pub layer_scales: [f32; 4],
    /// Positive periods rotate clockwise; negative periods counterclockwise.
    pub layer_rotation_seconds: [f32; 4],
    pub layer_opacities: [f32; 4],
    pub blob_count: u8,
    /// Multiplier: blobs complete an orbit in roughly 10-15 seconds at 1.0.
    pub drift_speed: f32,
    /// Soft-edge radius used by blobs; layers use blur_sigma_ratio.
    pub blur_radius: f32,
    pub saturation_boost: f32,
    /// Fixed brightness differences between blobs, never beat modulation.
    pub brightness_variation: f32,
    /// Multiplier for orbital translation, independent of drift speed.
    pub drift_amplitude: f32,
    pub brightness: f32,
    /// Center the Fluid transport group horizontally once a no-lyrics result is confirmed.
    pub center_when_no_lyrics: bool,
    /// Ease-out duration for switching between split and centered Fluid positions.
    pub no_lyrics_center_duration_ms: u16,
    pub dark_overlay: FluidOverlay,
    #[serde(default = "FluidOverlay::light", deserialize_with = "deserialize_light_overlay")]
    pub light_overlay: FluidOverlay,
    pub dark_lyrics: FluidDarkLyrics,
}
impl Default for FluidMeshConfig {
    fn default() -> Self {
        Self {
            fluid_mode: FluidMode::Layers,
            enabled: true,
            layer_count: 3,
            base_width: 128,
            blur_sigma_ratio: 0.04,
            layer_scales: [0.95, 1.35, 1.7, 1.7],
            layer_rotation_seconds: [60.0, -36.0, 44.0, -52.0],
            layer_opacities: [1.0, 0.55, 0.45, 0.35],
            blob_count: 6,
            drift_speed: 1.0,
            blur_radius: 10.0,
            saturation_boost: 1.4,
            brightness_variation: 0.28,
            drift_amplitude: 1.3,
            brightness: 1.0,
            center_when_no_lyrics: true,
            no_lyrics_center_duration_ms: 400,
            dark_overlay: FluidOverlay { opacity: 0.0, ..FluidOverlay::default() },
            light_overlay: FluidOverlay::light(),
            dark_lyrics: FluidDarkLyrics::default(),
        }
    }
}
impl FluidMeshConfig {
    /// Bound user supplied JSON values before allocating targets or updating time.
    pub fn sanitized(mut self) -> Self {
        fn finite(value: f32, fallback: f32, min: f32, max: f32) -> f32 {
            if value.is_finite() { value.clamp(min, max) } else { fallback }
        }
        fn overlay(mut value: FluidOverlay, baseline: FluidOverlay) -> FluidOverlay {
            for (channel, fallback) in value.mix.iter_mut().zip(baseline.mix) {
                *channel = finite(*channel, fallback, 0.0, 1.0);
            }
            value.opacity = finite(value.opacity, baseline.opacity, 0.0, 1.0);
            value.brightness = finite(value.brightness, baseline.brightness, 0.0, 2.0);
            value
        }
        self.layer_count = self.layer_count.clamp(3, 4);
        self.base_width = self.base_width.clamp(32, 512);
        self.blur_sigma_ratio = finite(self.blur_sigma_ratio, 0.04, 0.0, 0.25);
        let defaults = Self::default();
        for index in 0..4 {
            self.layer_scales[index] = finite(self.layer_scales[index], defaults.layer_scales[index], 0.5, 4.0);
            let period = finite(self.layer_rotation_seconds[index], defaults.layer_rotation_seconds[index], -600.0, 600.0);
            self.layer_rotation_seconds[index] = if period.abs() < 10.0 { defaults.layer_rotation_seconds[index] } else { period };
            self.layer_opacities[index] = finite(self.layer_opacities[index], defaults.layer_opacities[index], 0.0, 1.0);
        }
        self.blob_count = self.blob_count.clamp(5, 6);
        self.drift_speed = finite(self.drift_speed, 1.0, 0.0, 4.0);
        self.blur_radius = finite(self.blur_radius, 10.0, 2.0, 48.0);
        self.saturation_boost = finite(self.saturation_boost, 1.4, 0.0, 3.0);
        self.brightness_variation = finite(self.brightness_variation, 0.28, 0.0, 0.6);
        self.drift_amplitude = finite(self.drift_amplitude, 1.3, 0.0, 2.0);
        self.brightness = finite(self.brightness, 1.0, 0.0, 2.0);
        self.no_lyrics_center_duration_ms = self.no_lyrics_center_duration_ms.min(5000);
        self.dark_overlay = overlay(self.dark_overlay, defaults.dark_overlay);
        self.light_overlay = overlay(self.light_overlay, FluidOverlay::light());
        let lyrics = &mut self.dark_lyrics;
        let baseline = defaults.dark_lyrics;
        lyrics.shadow_radius_ratio = finite(lyrics.shadow_radius_ratio, baseline.shadow_radius_ratio, 0.0, 0.5);
        lyrics.shadow_opacity = finite(lyrics.shadow_opacity, baseline.shadow_opacity, 0.0, 1.0);
        self
    }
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
    /// Identifies presentation-specific geometry while keeping the parameter schema shared.
    pub layout_kind: LayoutKind,
    /// Keep Classic's light-theme readability adjustment; analytical presets use their exact curve.
    pub use_theme_inactive_opacity: bool,
    pub cover_mode: CoverMode,
    pub cover_shape: CoverShape,
    pub cover_width_ratio: f32,
    pub cover_corner_radius: f32,
    pub cover_corner_radius_ratio: f32,
    pub cover_x_ratio: f32,
    pub cover_y_ratio: f32,
    pub cover_height_ratio: f32,
    pub title_mode: TitleMode,
    pub controls_mode: ControlsMode,
    pub lyric_align: LyricAlign,
    pub lyric_x_start_ratio: f32,
    pub lyric_column_width_ratio: f32,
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
    pub fluid_mesh: FluidMeshConfig,
    pub geometry: PlayerGeometry,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    #[default]
    Classic,
    Fluid,
}

impl Default for PlayerLayout {
    fn default() -> Self {
        Self {
            description: "原版双栏封面与歌词布局".into(),
            layout_kind: LayoutKind::Classic,
            use_theme_inactive_opacity: true,
            cover_mode: CoverMode::Card,
            cover_shape: CoverShape::Card,
            cover_width_ratio: 0.46,
            cover_corner_radius: 16.0,
            cover_corner_radius_ratio: 0.0,
            cover_x_ratio: 0.0,
            cover_y_ratio: 0.0,
            cover_height_ratio: 0.0,
            title_mode: TitleMode::BelowLeft,
            controls_mode: ControlsMode::UnderCover,
            lyric_align: LyricAlign::Left,
            lyric_x_start_ratio: 0.46,
            lyric_column_width_ratio: 0.0,
            lyric_font_scale: 1.0,
            lyric_font_weight: 700,
            active_line_anchor: 0.24,
            blur_by_distance: DistanceCurve::classic_blur(),
            opacity_by_distance: DistanceCurve::classic_opacity(),
            past_line_opacity_transition: PastLineTransition::default(),
            past_line_blur_transition: PastLineTransition::default(),
            word_glow: WordGlow::default(),
            background_mode: BackgroundMode::ColorTint,
            fluid_mesh: FluidMeshConfig::default(),
            geometry: PlayerGeometry::default(),
        }
    }
}
impl PlayerLayout {
    pub fn fluid() -> &'static Self {
        static FLUID: OnceLock<PlayerLayout> = OnceLock::new();
        FLUID.get_or_init(|| {
            let mut layout: Self = serde_json::from_str(FLUID_JSON).expect("embedded Fluid layout");
            // Optional adjacent config is read once per process and affects Fluid only.
            // Render fixtures keep their embedded defaults unless a path is explicit.
            let explicit = std::env::var_os("AURALIS_FLUID_CONFIG").map(std::path::PathBuf::from);
            let path = explicit.or_else(|| {
                if crate::test_sandbox::is_active() { return None; }
                std::env::current_exe().ok().and_then(|p| p.parent().map(|p| {
                    let preferred = p.join("fluid.json");
                    if preferred.is_file() { preferred } else { p.join("fluid-background.json") }
                }))
            });
            if let Some(path) = path {
                if let Ok(bytes) = std::fs::read(&path) {
                    match serde_json::from_slice::<FluidMeshConfig>(&bytes) {
                        Ok(config) => layout.fluid_mesh = config.sanitized(),
                        Err(error) => eprintln!("Fluid background config {}: {error}", path.display()),
                    }
                }
            }
            // Opt-in comparison hook, read once at startup; never a settings-page option.
            match std::env::var("AURALIS_TEST_FLUID_MODE").as_deref() {
                Ok("layers") => layout.fluid_mesh.fluid_mode = FluidMode::Layers,
                Ok("blobs") => layout.fluid_mesh.fluid_mode = FluidMode::Blobs,
                _ => {}
            }
            layout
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
            &[
                LayoutPreset::Classic,
                LayoutPreset::ReCover,
                LayoutPreset::Fluid
            ]
        );
        assert_eq!(LayoutPreset::ReCover.effective(), LayoutPreset::ReCover);
        assert!(std::ptr::eq(
            LayoutPreset::ReCover.layout(),
            PlayerLayout::recover()
        ));
        for preset in [
            LayoutPreset::Classic,
            LayoutPreset::ReCover,
            LayoutPreset::Fluid,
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
        assert_eq!(
            serde_json::from_str::<LayoutPreset>("\"compact_right\"").unwrap(),
            LayoutPreset::Fluid
        );
        assert!(std::ptr::eq(
            LayoutPreset::Fluid.layout(),
            PlayerLayout::fluid()
        ));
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
    fn fluid_matches_requested_geometry_and_legacy_alias() {
        let layout = LayoutPreset::Fluid.layout();
        assert_eq!(layout.layout_kind, LayoutKind::Fluid);
        assert_eq!(layout.cover_width_ratio, 0.34);
        assert_eq!(layout.cover_height_ratio, 0.74);
        assert_eq!(layout.cover_x_ratio, 0.10);
        assert_eq!(layout.cover_y_ratio, 0.11);
        assert_eq!(layout.cover_corner_radius_ratio, 0.04);
        assert_eq!(layout.lyric_x_start_ratio, 0.53);
        assert_eq!(layout.lyric_column_width_ratio, 0.39);
        assert_eq!(FLUID_LYRIC_FONT_HEIGHT_RATIO, 0.052);
        assert_eq!(FLUID_LYRIC_EDGE_FADE_HEIGHT_RATIO, 0.12);
        for (width, height) in [(1400.0, 920.0), (900.0, 700.0), (1000.0, 700.0)] {
            let column_width = width * layout.lyric_column_width_ratio;
            let actual_cjk_font = height * FLUID_LYRIC_FONT_HEIGHT_RATIO * 1.14;
            assert!(actual_cjk_font * 8.0 <= column_width);
        }
        assert_eq!(layout.active_line_anchor, 0.34);
        assert_eq!(layout.controls_mode, ControlsMode::AutoHide);
        assert_eq!(layout.background_mode, BackgroundMode::FluidMesh);
        assert!((layout.blur_by_distance.sample(1) - 3.2).abs() < f32::EPSILON);
        assert!((layout.opacity_by_distance.evaluate(1, false) - 0.32).abs() < f32::EPSILON);
        assert!((layout.opacity_by_distance.evaluate(1, true) - 0.224).abs() < 0.001);
    }

    #[test]
    fn fluid_mesh_partial_config_keeps_theme_defaults_and_static_tier() {
        let layout: PlayerLayout = serde_json::from_str(
            r#"{"fluid_mesh":{"fluid_mode":"layers","enabled":false,"light_overlay":{"opacity":0.65}}}"#,
        ).unwrap();
        assert_eq!(layout.fluid_mesh.fluid_mode, FluidMode::Layers);
        assert!(!layout.fluid_mesh.enabled);
        assert_eq!(layout.fluid_mesh.layer_count, 3);
        assert_eq!(layout.fluid_mesh.blob_count, 6);
        assert_eq!(layout.fluid_mesh.saturation_boost, 1.4);
        assert_eq!(layout.fluid_mesh.light_overlay.mix, [1.0; 3]);
        assert_eq!(layout.fluid_mesh.light_overlay.opacity, 0.65);
        assert_eq!(layout.fluid_mesh.light_overlay.brightness, 1.0);
        assert_eq!(layout.background_mode, BackgroundMode::ColorTint);
        let empty: PlayerLayout = serde_json::from_str(r#"{"fluid_mesh":{"light_overlay":{}}}"#).unwrap();
        assert_eq!(empty.fluid_mesh, FluidMeshConfig::default());
        let fluid = PlayerLayout::fluid();
        assert_eq!(fluid.fluid_mesh, FluidMeshConfig::default());
        assert_eq!(serde_json::from_str::<PlayerLayout>(&serde_json::to_string(fluid).unwrap()).unwrap(), *fluid);
    }

    #[test]
    fn fluid_dark_lyrics_partial_overrides_preserve_mesh_and_theme_defaults() {
        let config: FluidMeshConfig = serde_json::from_str(
            r#"{"dark_lyrics":{"shadow_opacity":0.29}}"#,
        ).unwrap();
        assert_eq!(config.sanitized(), FluidMeshConfig {
            dark_lyrics: FluidDarkLyrics { shadow_opacity: 0.29, ..FluidDarkLyrics::default() },
            ..FluidMeshConfig::default()
        });
    }

    #[test]
    fn fluid_mesh_bounds_resource_counts_and_nonfinite_animation_values() {
        let config = FluidMeshConfig {
            layer_count: 255, blob_count: 0, drift_speed: f32::INFINITY,
            base_width: u32::MAX, blur_sigma_ratio: f32::NAN,
            layer_scales: [f32::NAN, 0.0, 8.0, 1.0],
            layer_rotation_seconds: [0.0, f32::NAN, 999.0, -999.0],
            layer_opacities: [-1.0, 2.0, f32::NAN, 0.5],
            blur_radius: -1.0, brightness: f32::NAN,
            light_overlay: FluidOverlay { mix: [-1.0, f32::NAN, 9.0], opacity: 3.0, brightness: -2.0 },
            ..FluidMeshConfig::default()
        }.sanitized();
        assert_eq!(config.layer_count, 4);
        assert_eq!(config.base_width, 512);
        assert_eq!(config.blur_sigma_ratio, 0.04);
        assert_eq!(config.layer_scales, [0.95, 0.5, 4.0, 1.0]);
        assert_eq!(config.layer_rotation_seconds, [60.0, -36.0, 600.0, -600.0]);
        assert_eq!(config.layer_opacities, [0.0, 1.0, 0.45, 0.5]);
        assert_eq!(config.blob_count, 5);
        assert_eq!(config.drift_speed, 1.0);
        assert_eq!(config.blur_radius, 2.0);
        assert_eq!(config.brightness, 1.0);
        assert_eq!(config.light_overlay.mix, [0.0, 1.0, 1.0]);
        assert_eq!(config.light_overlay.opacity, 1.0);
        assert_eq!(config.light_overlay.brightness, 0.0);
    }

    #[test]
    fn fluid_layers_cover_defaults_are_configurable_without_layout_changes() {
        let defaults = FluidMeshConfig::default();
        assert_eq!(defaults.fluid_mode, FluidMode::Layers);
        assert_eq!(defaults.base_width, 128);
        assert!((defaults.base_width as f32 * defaults.blur_sigma_ratio - 5.12).abs() < 0.001);
        assert_eq!(defaults.layer_scales[..3], [0.95, 1.35, 1.7]);
        assert_eq!(defaults.layer_rotation_seconds[..3], [60.0, -36.0, 44.0]);
        assert_eq!(defaults.layer_opacities[..3], [1.0, 0.55, 0.45]);
        assert_eq!(defaults.dark_overlay.opacity, 0.0);
        assert_eq!(defaults.light_overlay.opacity, 0.60);
        let custom: FluidMeshConfig = serde_json::from_str(
            r#"{"fluid_mode":"blobs","base_width":160,"blur_sigma_ratio":0.05,"layer_scales":[1.0,1.2,1.5,2.0],"layer_rotation_seconds":[70,-40,50,-60],"layer_opacities":[1,0.6,0.4,0.2]}"#,
        ).unwrap();
        assert_eq!(custom.fluid_mode, FluidMode::Blobs);
        assert_eq!(custom.base_width, 160);
        assert_eq!(custom.blur_sigma_ratio, 0.05);
        assert_eq!(custom.layer_scales, [1.0, 1.2, 1.5, 2.0]);
        assert_eq!(custom.layer_rotation_seconds, [70.0, -40.0, 50.0, -60.0]);
        assert_eq!(custom.layer_opacities, [1.0, 0.6, 0.4, 0.2]);
    }

}
