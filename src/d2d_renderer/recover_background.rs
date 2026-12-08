//! ReCover background only. No lyric, metadata, controls or layout state is changed here.
use super::*;
use crate::lyrics_adaptive::LyricsRenderTier;
use windows::Win32::Graphics::Direct2D::{D2D1_PROPERTY_TYPE_ENUM, D2D1_PROPERTY_TYPE_MATRIX_5X4};

const DOWNSAMPLE: u32 = 16;
const STRONG_BLUR: f32 = 10.0;
const UPPER_BLUR: f32 = 2.0;
const SATURATION: f32 = 1.3;
const UPPER_BODY_RATIO: f32 = 0.58;
const FADE_START_RATIO: f32 = 0.30;
const FADE_END_RATIO: f32 = 0.75;
// Identity only, not shared rendering state: prevent ABA after GPU surfaces are released.
static COMPOSITION_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

struct CachedCover {
    key: String,
    identity: usize,
    // Keep the identity alive so a replaced artwork cannot reuse a cached COM pointer.
    _source: ID2D1Bitmap1,
    width: u32,
    height: u32,
    tier: LyricsRenderTier,
    bottom: ID2D1Bitmap1,
    upper: Option<ID2D1BitmapBrush1>,
    composition: Option<CachedComposition>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CompositionKey {
    width: u32,
    height: u32,
    dpi: u32,
    base: [u32; 4],
    veil: [u32; 4],
}

struct CachedComposition {
    key: CompositionKey,
    bitmap: ID2D1Bitmap1,
    serial: u64,
}

#[derive(Default)]
pub(super) struct RecoverBackgroundState {
    covers: Vec<CachedCover>,
    mask: Option<ID2D1LinearGradientBrush>,
    composition_hits: u64,
    composition_misses: u64,
    last_composition_serial: Option<u64>,
}

impl RecoverBackgroundState {
    pub(super) fn has_surfaces(&self) -> bool {
        !self.covers.is_empty()
    }
}

impl CachedCover {
    fn bytes(&self) -> usize {
        // Include retained source refs conservatively, even though the artwork cache
        // shares them, so keeping old backgrounds can never evade this budget.
        let image = |bitmap: &ID2D1Bitmap1| { let size = unsafe { bitmap.GetPixelSize() };
            size.width as usize * size.height as usize * 4 };
        image(&self._source) + image(&self.bottom)
            + self.upper.as_ref().map_or(0, |_| self.width as usize * self.height as usize * 4)
            + self.composition.as_ref().map_or(0, |composition| image(&composition.bitmap))
    }
}

#[repr(C)]
struct MemoryStatus {
    length: u32, load: u32, total_phys: u64, avail_phys: u64, total_page: u64,
    avail_page: u64, total_virtual: u64, avail_virtual: u64, avail_extended: u64,
}
#[link(name = "kernel32")]
extern "system" { fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32; }

fn memory_budget(total_phys: u64, avail_phys: u64, load: u32) -> usize {
    const MIB: usize = 1024 * 1024;
    if load >= 85 || avail_phys < 1024 * 1024 * 1024 { 16 * MIB }
    else if total_phys < 8 * 1024 * 1024 * 1024 { 32 * MIB } else { 64 * MIB }
}

// Query no more than once per second; no user configuration or global theme state.
thread_local! { static MEMORY_BUDGET: std::cell::RefCell<Option<(std::time::Instant, usize)>> = const { std::cell::RefCell::new(None) }; }

fn reduced_size(width: u32, height: u32) -> (u32, u32) {
    (
        width.div_ceil(DOWNSAMPLE).max(1),
        height.div_ceil(DOWNSAMPLE).max(1),
    )
}

fn fade_alpha(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

fn fill_crop(width: f32, height: f32, ratio: f32) -> D2D_RECT_F {
    let (w, h) = if width / height > ratio {
        (height * ratio, height)
    } else {
        (width, width / ratio)
    };
    D2D_RECT_F {
        left: (width - w) * 0.5,
        top: (height - h) * 0.5,
        right: (width + w) * 0.5,
        bottom: (height + h) * 0.5,
    }
}

impl D2DRenderer {
    /// Shared fullscreen bitmap budget. Reserve 2 MiB for fixed Classic/Compact
    /// surfaces, then divide the reusable pool 3/4 backgrounds and 1/4 lyric lines.
    /// Swapchain, transition and in-flight effect scratch are working surfaces.
    pub fn lyrics_cache_budget_bytes(&self) -> usize {
        MEMORY_BUDGET.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some((at, budget)) = *cache { if at.elapsed().as_secs_f32() < 1.0 { return budget; } }
            let mut status = MemoryStatus { length: std::mem::size_of::<MemoryStatus>() as u32,
                load: 0, total_phys: 0, avail_phys: 0, total_page: 0, avail_page: 0,
                total_virtual: 0, avail_virtual: 0, avail_extended: 0 };
            let budget = if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 {
                memory_budget(status.total_phys, status.avail_phys, status.load)
            } else { 32 * 1024 * 1024 };
            *cache = Some((std::time::Instant::now(), budget)); budget
        })
    }

    fn retain_recover_cover(state: &mut RecoverBackgroundState, cover: CachedCover, budget: usize) {
        state.covers.push(cover);
        while state.covers.iter().map(CachedCover::bytes).sum::<usize>() > budget {
            // Vec is ordered least- to most-recently used. Oversized individual
            // entries are rendered normally and simply not retained.
            state.covers.remove(0);
        }
    }

    /// Identity of the pristine background actually drawn this frame.
    pub fn recover_composition_signature(&self) -> Option<u64> {
        self.recover_background.borrow().last_composition_serial
    }

    /// Diagnostics only; reset when the lyric background surfaces are released.
    pub fn recover_composition_cache_counts(&self) -> (u64, u64) {
        let state = self.recover_background.borrow();
        (state.composition_hits, state.composition_misses)
    }

    fn recover_composition_key(&self, base: Color, opacity: f32) -> CompositionKey {
        let veil = self.theme.mix_color(
            Color::rgba(0, 0, 0, 0.30 * opacity),
            Color::rgba(255, 255, 255, 0.50 * opacity),
        );
        let bits = |color: Color| [color.r.to_bits(), color.g.to_bits(), color.b.to_bits(), color.a.to_bits()];
        CompositionKey { width: self.width_px, height: self.height_px, dpi: self.dpi_scale.to_bits(),
            base: bits(base), veil: bits(veil) }
    }

    /// A miss requires a full background frame before any foreground is painted.
    pub fn has_recover_background_cache(&self, key: &str, base: Color, opacity: f32) -> bool {
        if opacity != 1.0 || self.in_lyrics_transition_sheet { return false; }
        let stem = crate::am_api::artwork_canonical_stem(key);
        let Some(art) = self.hero_cache.get(&stem).or_else(|| self.thumb_cache.get(&stem)) else { return false; };
        let key = self.recover_composition_key(base, opacity);
        self.recover_background.borrow().covers.iter().any(|cover| {
            cover.key == stem && cover.identity == art.bitmap.as_raw() as usize
                && cover.width == art.width.max(1) && cover.height == art.height.max(1)
                && cover.tier == self.lyrics_adaptive_tier
                && cover.composition.as_ref().is_some_and(|composition| composition.key == key)
        })
    }

    fn recover_surface(dc: &ID2D1DeviceContext, width: u32, height: u32) -> Option<ID2D1Bitmap1> {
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
            dc.CreateBitmap(D2D_SIZE_U { width, height }, None, 0, &properties)
                .ok()
        }
    }

    /// A separate context never changes the active frame target, layers or dirty clip.
    fn with_recover_target(
        dc: &ID2D1DeviceContext,
        target: &ID2D1Bitmap1,
        draw: impl FnOnce() -> Option<()>,
    ) -> Option<()> {
        unsafe {
            dc.SetTarget(target);
            dc.BeginDraw();
            dc.Clear(None);
            let result = draw();
            let submitted = dc.EndDraw(None, None).is_ok();
            dc.SetTarget(None::<&ID2D1Image>);
            if submitted {
                result
            } else {
                None
            }
        }
    }

    fn bake_recover_layer(
        dc: &ID2D1DeviceContext,
        source: &ID2D1Bitmap1,
        width: u32,
        height: u32,
        sigma: f32,
        saturation: f32,
    ) -> Option<ID2D1Bitmap1> {
        let scaled = Self::recover_surface(dc, width, height)?;
        let baked = Self::recover_surface(dc, width, height)?;
        let full = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: width as f32,
            bottom: height as f32,
        };
        Self::with_recover_target(dc, &scaled, || {
            unsafe {
                dc.DrawBitmap(
                    source,
                    Some(&full),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
            Some(())
        })?;
        let blur = unsafe { dc.CreateEffect(&CLSID_D2D1GaussianBlur).ok()? };
        let color = unsafe { dc.CreateEffect(&CLSID_D2D1ColorMatrix).ok()? };
        let result = Self::with_recover_target(dc, &baked, || {
            unsafe {
                color.SetInput(0, &scaled, true);
                color
                    .SetValue(
                        D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32,
                        D2D1_PROPERTY_TYPE_MATRIX_5X4,
                        &mat5x4_bytes(Self::build_glass_vibrancy_matrix(saturation, 1.0, 0.0)),
                    )
                    .ok()?;
                blur.SetInput(0, &color.GetOutput().ok()?, true);
                blur.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                    D2D1_PROPERTY_TYPE_FLOAT,
                    &sigma.to_le_bytes(),
                )
                .ok()?;
                blur.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
                    D2D1_PROPERTY_TYPE_ENUM,
                    &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes(),
                )
                .ok()?;
                dc.DrawImage(
                    &blur.GetOutput().ok()?,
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
            color.SetInput(0, None::<&ID2D1Image>, true);
        }
        result?;
        Some(baked)
    }

    pub fn draw_recover_background(&self, key: &str, rect: RectF, opacity: f32, base: Color) -> bool {
        if rect.w <= 1.0 || rect.h <= 1.0 || opacity <= 0.001 {
            return false;
        }
        self.protect_artwork(key);
        let stem = crate::am_api::artwork_canonical_stem(key);
        let Some(art) = self
            .hero_cache
            .get(&stem)
            .or_else(|| self.thumb_cache.get(&stem))
        else {
            return false;
        };
        self.touch_art_entry(art);
        let source = art.bitmap.clone();
        let (width, height) = (art.width.max(1), art.height.max(1));
        let identity = source.as_raw() as usize;
        let viewport = RectF::new(rect.x, rect.y, self.logical_width(), self.logical_height());
        let mut state = self.recover_background.borrow_mut();
        state.last_composition_serial = None;
        let budget = self.lyrics_cache_budget_bytes().saturating_sub(2 * 1024 * 1024) * 3 / 4;
        state.covers.retain(|cover| cover.tier == self.lyrics_adaptive_tier);
        let found = state.covers.iter().position(|cover| {
            cover.key == stem
                && cover.identity == identity
                && cover.width == width
                && cover.height == height
        });
        let mut cover = if let Some(index) = found {
            state.covers.remove(index)
        } else {
            let Some(bake_dc) = (unsafe {
                self.dc.GetDevice().ok().and_then(|device| {
                    device
                        .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                        .ok()
                })
            }) else {
                return false;
            };
            let downsample = if self.lyrics_adaptive_tier == LyricsRenderTier::Full { DOWNSAMPLE } else { 24 };
            let (small_w, small_h) = if downsample == DOWNSAMPLE { reduced_size(width, height) }
                else { (width.div_ceil(downsample).max(1), height.div_ceil(downsample).max(1)) };
            let Some(bottom) = Self::bake_recover_layer(
                &bake_dc,
                &source,
                small_w,
                small_h,
                STRONG_BLUR,
                SATURATION,
            ) else {
                return false;
            };
            let upper = if self.lyrics_adaptive_tier == LyricsRenderTier::Reduced { None } else {
            let Some(upper_bitmap) =
                Self::bake_recover_layer(&bake_dc, &source, width, height, UPPER_BLUR, 1.0)
            else {
                return false;
            };
            let properties = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
            };
            let Ok(upper) = (unsafe {
                self.dc
                    .CreateBitmapBrush(&upper_bitmap, Some(&properties), None)
            }) else {
                return false;
            };
            Some(upper)
            };
            CachedCover {
                key: stem,
                identity,
                _source: source,
                width,
                height,
                tier: self.lyrics_adaptive_tier,
                bottom,
                upper,
                composition: None,
            }
        };
        let composition_key = self.recover_composition_key(base, opacity);
        let can_cache = opacity == 1.0 && !self.in_lyrics_transition_sheet
            && viewport.x == 0.0 && viewport.y == 0.0;
        if can_cache {
            if let Some(composition) = cover.composition.as_ref().filter(|cached| cached.key == composition_key) {
                // This is a pixel copy of the original rendered result, not a second blur or
                // resampling pass. Preserve the original physical pixel grid at fractional DPI.
                unsafe {
                    // An opaque cached background replaces the restored pixels. Avoid
                    // reading/blending the old swapchain pixels on this fullscreen path.
                    let blend = self.dc.GetPrimitiveBlend();
                    if base.a == 1.0 { self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY); }
                    self.dc.DrawBitmap(&composition.bitmap, Some(&to_d2d_rect(viewport)), 1.0,
                        windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
                    if base.a == 1.0 { self.dc.SetPrimitiveBlend(blend); }
                }
                state.composition_hits = state.composition_hits.saturating_add(1);
                state.last_composition_serial = Some(composition.serial);
                Self::retain_recover_cover(&mut state, cover, budget);
                return true;
            }
        }
        state.composition_misses = state.composition_misses.saturating_add(1);
        if state.mask.is_none() {
            let stops: Vec<_> = (0..=32)
                .map(|i| {
                    let t = i as f32 / 32.0;
                    D2D1_GRADIENT_STOP {
                        position: t,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: fade_alpha(t),
                        },
                    }
                })
                .collect();
            state.mask = unsafe {
                ID2D1RenderTarget::CreateGradientStopCollection(
                    &self.dc,
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )
                .ok()
                .and_then(|stops| {
                    self.dc
                        .CreateLinearGradientBrush(
                            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: pt2(0.0, 0.0),
                                endPoint: pt2(1.0, 0.0),
                            },
                            None,
                            &stops,
                        )
                        .ok()
                })
            };
        }
        let Some(mask) = state.mask.as_ref() else {
            return false;
        };
        let upper_rect = RectF::new(
            viewport.x,
            viewport.y,
            viewport.w * FADE_END_RATIO,
            viewport.h,
        );
        // Text-parameter contract: image composition is 58% wide; its clamped edge extends
        // to the separately specified 75% mask endpoint, avoiding a hard cut at 58%.
        let body_width = viewport.w * UPPER_BODY_RATIO;
        let scale = (body_width / width as f32).max(viewport.h / height as f32);
        unsafe {
            self.dc.DrawBitmap(
                &cover.bottom,
                Some(&to_d2d_rect(viewport)),
                opacity,
                D2D1_INTERPOLATION_MODE_LINEAR,
                Some(&fill_crop(
                    cover.bottom.GetPixelSize().width as f32,
                    cover.bottom.GetPixelSize().height as f32,
                    viewport.w / viewport.h,
                )),
                None,
            );
            mask.SetStartPoint(pt2(viewport.x + viewport.w * FADE_START_RATIO, viewport.y));
            mask.SetEndPoint(pt2(viewport.x + viewport.w * FADE_END_RATIO, viewport.y));
            if let Some(upper) = &cover.upper {
            upper.SetOpacity(opacity);
            upper.SetTransform(&Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: viewport.x + (body_width - width as f32 * scale) * 0.5,
                M32: viewport.y + (viewport.h - height as f32 * scale) * 0.5,
            });
            let parameters = D2D1_LAYER_PARAMETERS1 {
                contentBounds: to_d2d_rect(upper_rect),
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(Some(mask.cast().unwrap())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.PushLayer(&parameters, None);
            self.dc
                .FillRectangle(&to_d2d_rect(upper_rect), upper);
            self.dc.PopLayer();
            let _ = std::mem::ManuallyDrop::into_inner(parameters.opacityBrush);
            }
        }
        // Theme changes only the final uniform veil, so cached artwork is theme-independent.
        self.fill_rect(
            viewport,
            self.theme.mix_color(
                Color::rgba(0, 0, 0, 0.30 * opacity),
                Color::rgba(255, 255, 255, 0.50 * opacity),
            ),
        );
        // Capture only a pristine, full-frame background, before the caller paints lyrics or
        // controls. CopyFromBitmap retains the exact UNORM bytes of the original composition.
        // A partial frame still contains old foreground elsewhere, so it must never be captured.
        if can_cache && !self.dirty_state.borrow().active_dirty_clip_pushed {
            if let Some(target) = self.active_draw_target() {
                let mut properties = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0 * self.dpi_scale, dpiY: 96.0 * self.dpi_scale,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_NONE, colorContext: std::mem::ManuallyDrop::new(None),
                };
                unsafe {
                    target.GetDpi(&mut properties.dpiX, &mut properties.dpiY);
                    if let Ok(bitmap) = self.dc.CreateBitmap(target.GetPixelSize(), None, 0, &properties) {
                        self.flush_dc();
                        if bitmap.CopyFromBitmap(None, target, None).is_ok() {
                            let serial = COMPOSITION_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            cover.composition = Some(CachedComposition { key: composition_key, bitmap, serial });
                            state.last_composition_serial = Some(serial);
                        }
                    }
                }
            }
        }
        Self::retain_recover_cover(&mut state, cover, budget);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recover_background_parameters_match_contract() {
        assert_eq!(reduced_size(512, 256), (32, 16));
        assert_eq!(reduced_size(1, 1), (1, 1));
        assert_eq!(SATURATION, 1.3);
        assert_eq!(
            (UPPER_BODY_RATIO, FADE_START_RATIO, FADE_END_RATIO),
            (0.58, 0.30, 0.75)
        );
    }
    #[test]
    fn fullscreen_bitmap_budget_tracks_physical_memory_and_pressure() {
        let gib = 1024 * 1024 * 1024;
        let mib = 1024 * 1024;
        assert_eq!(memory_budget(16 * gib, 8 * gib, 50), 64 * mib);
        assert_eq!(memory_budget(4 * gib, 2 * gib, 50), 32 * mib);
        assert_eq!(memory_budget(16 * gib, 8 * gib, 85), 16 * mib);
        assert_eq!(memory_budget(16 * gib, gib - 1, 50), 16 * mib);
    }
    #[test]
    fn recover_mask_has_smooth_monotonic_endpoints() {
        assert_eq!(fade_alpha(0.0), 1.0);
        assert_eq!(fade_alpha(1.0), 0.0);
        assert_eq!(fade_alpha(0.5), 0.5);
        for i in 0..100 {
            assert!(fade_alpha(i as f32 / 100.0) >= fade_alpha((i + 1) as f32 / 100.0));
        }
    }
}
