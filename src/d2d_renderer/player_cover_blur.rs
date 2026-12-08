//! CompactRight's static, small-surface album backdrop. Classic never enters this path.

use super::*;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::{D2D1_PROPERTY_TYPE_ENUM, D2D1_PROPERTY_TYPE_MATRIX_5X4};

pub const COVER_BLUR_THUMB_SIZE: u32 = 96;
pub const COVER_BLUR_CACHE_BUDGET_BYTES: usize = 1024 * 1024;
const COVER_BLUR_SURFACE_BYTES: usize =
    COVER_BLUR_THUMB_SIZE as usize * COVER_BLUR_THUMB_SIZE as usize * 4;
// Reserve current + from even if they alias cached entries. This conservative
// accounting bounds retained surfaces during interrupted 400ms crossfades too.
const COVER_BLUR_TRANSITION_RESERVE_BYTES: usize = 2 * COVER_BLUR_SURFACE_BYTES;
const COVER_BLUR_CACHE_CAPACITY: usize =
    (COVER_BLUR_CACHE_BUDGET_BYTES - COVER_BLUR_TRANSITION_RESERVE_BYTES)
        / COVER_BLUR_SURFACE_BYTES;
pub const COVER_BLUR_SIGMA: f32 = 10.0;
pub const COVER_BLUR_BRIGHTNESS: f32 = 0.55;
pub const COVER_BLUR_SATURATION: f32 = 1.15;
pub const COVER_BLUR_CROSSFADE: Duration = Duration::from_millis(400);
const LYRIC_GLOW_ALPHA: f32 = 0.12;

pub(super) struct CoverBlurState {
    cache: IndexLru<String, ID2D1Bitmap1>,
    current_key: String,
    current: Option<ID2D1Bitmap1>,
    from: Option<ID2D1Bitmap1>,
    started_at: Option<Instant>,
    glow: Color,
    from_glow: Color,
    blur: Option<ID2D1Effect>,
    vibrancy: Option<ID2D1Effect>,
}

impl Default for CoverBlurState {
    fn default() -> Self {
        Self {
            cache: IndexLru::with_capacity(COVER_BLUR_CACHE_CAPACITY),
            current_key: String::new(),
            current: None,
            from: None,
            started_at: None,
            glow: Color::rgb(232, 226, 220),
            from_glow: Color::rgb(232, 226, 220),
            blur: None,
            vibrancy: None,
        }
    }
}

impl CoverBlurState {
    pub(super) fn has_surfaces(&self) -> bool {
        !self.cache.is_empty() || self.current.is_some() || self.from.is_some()
    }
}

fn crossfade_progress(start: Option<Instant>, now: Instant) -> f32 {
    start.map_or(1.0, |start| {
        (now.saturating_duration_since(start).as_secs_f32() / COVER_BLUR_CROSSFADE.as_secs_f32())
            .clamp(0.0, 1.0)
    })
}

/// Rec.709 saturation, followed by an RGB-only brightness multiplier. Alpha stays opaque.
fn backdrop_color_matrix() -> [f32; 20] {
    let mut matrix = D2DRenderer::build_glass_vibrancy_matrix(COVER_BLUR_SATURATION, 1.0, 0.0);
    for coefficient in &mut matrix[..12] {
        *coefficient *= COVER_BLUR_BRIGHTNESS;
    }
    matrix
}

/// Center-crop the source while preserving its aspect ratio.
fn aspect_fill_source(width: f32, height: f32, target_ratio: f32) -> D2D_RECT_F {
    let width = width.max(1.0);
    let height = height.max(1.0);
    let ratio = target_ratio.max(0.001);
    let (crop_w, crop_h) = if width / height > ratio {
        (height * ratio, height)
    } else {
        (width, width / ratio)
    };
    let x = (width - crop_w) * 0.5;
    let y = (height - crop_h) * 0.5;
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + crop_w,
        bottom: y + crop_h,
    }
}

impl D2DRenderer {
    #[cfg(debug_assertions)]
    pub fn player_cover_blur_debug_state(&self) -> (usize, f32, bool) {
        (
            self.player_cover_blur.cache.len(),
            crossfade_progress(
                self.player_cover_blur.started_at,
                crate::test_sandbox::mesh_bake_now(),
            ),
            self.player_cover_blur.from.is_some(),
        )
    }

    /// Include this in paused-page repaint scheduling until the final 400 ms frame is drawn.
    pub fn player_cover_blur_is_animating(&self) -> bool {
        self.player_cover_blur.started_at.is_some()
            && crossfade_progress(
                self.player_cover_blur.started_at,
                crate::test_sandbox::mesh_bake_now(),
            ) < 1.0
    }

    /// Pre-frame dirty-plan query; thumbnail arrival is otherwise handled by normal artwork events.
    pub fn will_player_cover_blur_change(&self, artwork_key: Option<&str>) -> bool {
        if self.player_cover_blur.started_at.is_some() {
            // Also request the completion frame, which clears the transition state.
            return true;
        }
        artwork_key.is_some_and(|key| {
            self.player_cover_blur.current_key != crate::am_api::artwork_canonical_stem(key)
        })
    }

    fn new_player_cover_blur_surface(&self) -> Option<ID2D1Bitmap1> {
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        unsafe {
            self.dc
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: COVER_BLUR_THUMB_SIZE,
                        height: COVER_BLUR_THUMB_SIZE,
                    },
                    None,
                    0,
                    &properties,
                )
                .ok()
        }
    }

    /// All target changes are confined to this helper; restore the actual active target, DPI,
    /// transform and dirty clip even if an effect fails. Called only at layer depth zero.
    fn with_player_cover_target(
        &mut self,
        target: &ID2D1Bitmap1,
        draw: impl FnOnce(&mut Self) -> Option<()>,
    ) -> Option<()> {
        let previous_target = self.active_draw_target()?.clone();
        let mut previous_transform = Matrix3x2::identity();
        self.suspend_dirty_clip();
        let result = unsafe {
            self.dc.GetTransform(&mut previous_transform);
            self.dc.SetTarget(target);
            self.dc.SetDpi(96.0, 96.0);
            self.dc.SetTransform(&Matrix3x2::identity());
            let result = draw(self);
            self.flush_dc();
            self.dc.SetTarget(&previous_target);
            let dpi = 96.0 * self.dpi_scale;
            self.dc.SetDpi(dpi, dpi);
            self.dc.SetTransform(&previous_transform);
            result
        };
        self.resume_dirty_clip();
        result
    }

    fn bake_player_cover_blur(
        &mut self,
        source: &ID2D1Bitmap1,
        width: f32,
        height: f32,
    ) -> Option<ID2D1Bitmap1> {
        let thumb = self.new_player_cover_blur_surface()?;
        let baked = self.new_player_cover_blur_surface()?;
        if self.player_cover_blur.blur.is_none() {
            self.player_cover_blur.blur =
                unsafe { self.dc.CreateEffect(&CLSID_D2D1GaussianBlur).ok() };
        }
        if self.player_cover_blur.vibrancy.is_none() {
            self.player_cover_blur.vibrancy =
                unsafe { self.dc.CreateEffect(&CLSID_D2D1ColorMatrix).ok() };
        }
        let blur = self.player_cover_blur.blur.as_ref()?.clone();
        let vibrancy = self.player_cover_blur.vibrancy.as_ref()?.clone();
        let full = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: COVER_BLUR_THUMB_SIZE as f32,
            bottom: COVER_BLUR_THUMB_SIZE as f32,
        };
        let crop = aspect_fill_source(width, height, 1.0);
        self.with_player_cover_target(&thumb, |renderer| {
            unsafe {
                renderer.dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                }));
                renderer.dc.DrawBitmap(
                    source,
                    Some(&full),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    Some(&crop),
                    None,
                );
            }
            Some(())
        })?;
        let result = self.with_player_cover_target(&baked, |renderer| {
            unsafe {
                renderer.dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                }));
                vibrancy.SetInput(0, &thumb, true);
                // SetValue validates the declared property type, even for the same raw bytes.
                // BLOB fails here with E_INVALIDARG; the shader contract is MATRIX_5X4.
                vibrancy
                    .SetValue(
                        D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32,
                        D2D1_PROPERTY_TYPE_MATRIX_5X4,
                        &mat5x4_bytes(backdrop_color_matrix()),
                    )
                    .ok()?;
                let colored = vibrancy.GetOutput().ok()?;
                blur.SetInput(0, &colored, true);
                blur.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                    D2D1_PROPERTY_TYPE_FLOAT,
                    &COVER_BLUR_SIGMA.to_le_bytes(),
                )
                .ok()?;
                blur.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
                    // Effect enum properties reject UINT32 with E_INVALIDARG.
                    D2D1_PROPERTY_TYPE_ENUM,
                    &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes(),
                )
                .ok()?;
                blur.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32,
                    D2D1_PROPERTY_TYPE_ENUM,
                    &(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32).to_le_bytes(),
                )
                .ok()?;
                let image = blur.GetOutput().ok()?;
                renderer.dc.DrawImage(
                    &image,
                    Some(&pt2(0.0, 0.0)),
                    Some(&full),
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
            }
            Some(())
        });
        unsafe {
            blur.SetInput(0, None::<&ID2D1Image>, true);
            vibrancy.SetInput(0, None::<&ID2D1Image>, true);
        }
        result?;
        self.gpu_staging_dirty = true;
        Some(baked)
    }

    /// Snapshot the *visible blend*, so changing albums again mid-fade does not jump to either end.
    fn snapshot_player_cover_blur(&mut self, now: Instant) -> Option<ID2D1Bitmap1> {
        let current = self.player_cover_blur.current.as_ref()?.clone();
        let Some(from) = self.player_cover_blur.from.clone() else {
            return Some(current);
        };
        let progress = crossfade_progress(self.player_cover_blur.started_at, now);
        if progress >= 1.0 {
            return Some(current);
        }
        let snapshot = self.new_player_cover_blur_surface()?;
        let full = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: COVER_BLUR_THUMB_SIZE as f32,
            bottom: COVER_BLUR_THUMB_SIZE as f32,
        };
        self.with_player_cover_target(&snapshot, |renderer| {
            unsafe {
                renderer.dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                }));
                renderer.dc.DrawBitmap(
                    &from,
                    Some(&full),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
                renderer.dc.DrawBitmap(
                    &current,
                    Some(&full),
                    progress,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
            Some(())
        })?;
        Some(snapshot)
    }

    /// 96 px GPU thumbnail -> colour adjustment -> Gaussian blur -> aspect-fill viewport.
    /// Byte-budgeted album LRU; no new artwork decoder, request or per-frame bake.
    /// Must be invoked before any clip/layer owned by playback-page content.
    pub fn draw_player_cover_blur_bg(
        &mut self,
        win_rect: RectF,
        artwork_key: Option<&str>,
        lyric_region: RectF,
        palette: &[Color; 4],
    ) -> bool {
        if self.target_bitmap.is_none() || win_rect.w <= 0.0 || win_rect.h <= 0.0 {
            return false;
        }
        let Some(key) = artwork_key else {
            return false;
        };
        let stem = crate::am_api::artwork_canonical_stem(key);
        self.protect_artwork(key);
        let cached = self.player_cover_blur.cache.get_touch(&stem).cloned();
        let target = cached.or_else(|| {
            let art = self
                .hero_cache
                .get(&stem)
                .or_else(|| self.thumb_cache.get(&stem))?;
            self.touch_art_entry(art);
            let (source, width, height) = (art.bitmap.clone(), art.width as f32, art.height as f32);
            let baked = self.bake_player_cover_blur(&source, width, height)?;
            self.player_cover_blur.cache.insert(
                stem.clone(),
                baked.clone(),
                COVER_BLUR_CACHE_CAPACITY,
            );
            Some(baked)
        });
        let now = crate::test_sandbox::mesh_bake_now();
        let mut changed = false;
        if let Some(target) = target {
            if self.player_cover_blur.current_key != stem {
                let old_progress = crossfade_progress(self.player_cover_blur.started_at, now);
                let visible_glow = self
                    .player_cover_blur
                    .from_glow
                    .lerp(self.player_cover_blur.glow, old_progress);
                let from = self.snapshot_player_cover_blur(now);
                self.player_cover_blur.current = Some(target);
                self.player_cover_blur.from = from;
                self.player_cover_blur.from_glow = visible_glow;
                self.player_cover_blur.glow = palette[1].lerp(Color::rgb(232, 226, 220), 0.20);
                self.player_cover_blur.started_at =
                    self.player_cover_blur.from.as_ref().map(|_| now);
                self.player_cover_blur.current_key = stem;
                changed = true;
            }
        }
        // Keep the last valid album while the new artwork is downloading/decoding, avoiding a flash.
        let Some(current) = self.player_cover_blur.current.clone() else {
            return false;
        };
        let progress = crossfade_progress(self.player_cover_blur.started_at, now);
        if changed || self.player_cover_blur.started_at.is_some() {
            // Existing playback-glass signatures use this revision to invalidate captured backgrounds.
            self.mesh_aurora_bake_seq = self.mesh_aurora_bake_seq.wrapping_add(1);
        }
        let crop = aspect_fill_source(
            COVER_BLUR_THUMB_SIZE as f32,
            COVER_BLUR_THUMB_SIZE as f32,
            win_rect.w / win_rect.h,
        );
        unsafe {
            let destination = to_d2d_rect(win_rect);
            if let Some(from) = self.player_cover_blur.from.as_ref() {
                self.dc.DrawBitmap(
                    from,
                    Some(&destination),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    Some(&crop),
                    None,
                );
            }
            self.dc.DrawBitmap(
                &current,
                Some(&destination),
                if self.player_cover_blur.from.is_some() {
                    progress
                } else {
                    1.0
                },
                D2D1_INTERPOLATION_MODE_LINEAR,
                Some(&crop),
                None,
            );
        }
        if progress >= 1.0 {
            self.player_cover_blur.from = None;
            self.player_cover_blur.started_at = None;
        }
        let glow = self
            .player_cover_blur
            .from_glow
            .lerp(self.player_cover_blur.glow, progress);
        self.fill_radial_glow(
            lyric_region.center_x(),
            lyric_region.center_y(),
            (lyric_region.w * 0.70).max(1.0),
            (lyric_region.h * 0.66).max(1.0),
            glow.with_alpha(LYRIC_GLOW_ALPHA),
            glow.with_alpha(0.0),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_blur_fade_is_exactly_400ms_and_never_runs_backwards() {
        let start = Instant::now();
        assert_eq!(crossfade_progress(None, start), 1.0);
        assert_eq!(crossfade_progress(Some(start), start), 0.0);
        assert_eq!(
            crossfade_progress(Some(start), start + Duration::from_millis(200)),
            0.5
        );
        assert_eq!(
            crossfade_progress(Some(start), start + Duration::from_millis(400)),
            1.0
        );
        assert_eq!(
            crossfade_progress(Some(start), start + Duration::from_secs(3)),
            1.0
        );
        assert_eq!(
            crossfade_progress(Some(start + Duration::from_secs(1)), start),
            0.0
        );
    }

    #[test]
    fn cover_blur_colour_matrix_has_requested_gain_and_keeps_alpha() {
        let matrix = backdrop_color_matrix();
        for row in 0..3 {
            let sum = matrix[row] + matrix[4 + row] + matrix[8 + row];
            assert!((sum - COVER_BLUR_BRIGHTNESS).abs() < 0.00001);
        }
        assert_eq!(matrix[15], 1.0);
        assert_eq!(&matrix[16..], &[0.0, 0.0, 0.0, 0.0]);
        assert!(matrix[0] > COVER_BLUR_BRIGHTNESS);
    }

    #[test]
    fn cover_blur_cache_keeps_recent_albums_within_one_mib_including_transition() {
        let mut cache = IndexLru::with_capacity(COVER_BLUR_CACHE_CAPACITY);
        for album in 0..COVER_BLUR_CACHE_CAPACITY {
            cache.insert(album, album, COVER_BLUR_CACHE_CAPACITY);
        }
        assert_eq!(cache.get_touch(&0), Some(&0));
        cache.insert(COVER_BLUR_CACHE_CAPACITY, COVER_BLUR_CACHE_CAPACITY, COVER_BLUR_CACHE_CAPACITY);
        assert_eq!(cache.len(), COVER_BLUR_CACHE_CAPACITY);
        assert_eq!(cache.get_peek(&1), None);
        assert_eq!(cache.get_peek(&0), Some(&0));
        assert_eq!(cache.keys_oldest_to_newest()[0], 2);
        for album in COVER_BLUR_CACHE_CAPACITY + 1..1024 {
            cache.insert(album, album, COVER_BLUR_CACHE_CAPACITY);
            let retained_bytes = cache.len() * COVER_BLUR_SURFACE_BYTES
                + COVER_BLUR_TRANSITION_RESERVE_BYTES;
            assert!(retained_bytes <= COVER_BLUR_CACHE_BUDGET_BYTES);
        }
        // An additional cached surface would cross the byte ceiling, proving
        // this limit comes from memory rather than an arbitrary album count.
        assert!((cache.len() + 1) * COVER_BLUR_SURFACE_BYTES
            + COVER_BLUR_TRANSITION_RESERVE_BYTES > COVER_BLUR_CACHE_BUDGET_BYTES);
    }

    #[test]
    fn cover_blur_aspect_fill_never_stretches_a_portrait_cover() {
        let crop = aspect_fill_source(96.0, 96.0, 16.0 / 9.0);
        assert_eq!(crop.left, 0.0);
        assert_eq!(crop.right, 96.0);
        assert!((crop.bottom - crop.top - 54.0).abs() < 0.001);
        let crop = aspect_fill_source(100.0, 200.0, 1.0);
        assert_eq!(
            (crop.left, crop.top, crop.right, crop.bottom),
            (0.0, 50.0, 100.0, 150.0)
        );
    }
}
