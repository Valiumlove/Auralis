//! Fluid-only cover mesh. CPU samples are retained per cover; GPU objects are reused per frame.
mod shadow {
use super::*;
use windows::Win32::Graphics::Direct2D::D2D1_TEXT_ANTIALIAS_MODE_ALIASED;

#[derive(Default)]
pub(super) struct TextShadow {
    layout: Option<IDWriteTextLayout>,
    radius: f32,
    mask: Option<Mask>,
}

struct Mask {
    bounds: RectF,
    bitmap: ID2D1Bitmap1,
}

impl TextShadow {
    pub(super) fn draw(
        &mut self, dc: &ID2D1DeviceContext, offscreen: &ID2D1DeviceContext,
        layout: &IDWriteTextLayout, origin: Vector2, radius: f32, opacity: f32,
    ) {
        if radius <= 0.0 || opacity <= 0.0 { return; }
        if self.layout.as_ref() != Some(layout) || self.radius != radius {
            // Retain the layout even on failure so an unsupported effect cannot retry every frame.
            self.layout = Some(layout.clone());
            self.radius = radius;
            self.mask = Mask::bake(offscreen, layout, radius);
        }
        let Some(mask) = &self.mask else { return; };
        let mut dest = mask.bounds;
        dest.x += origin.X;
        dest.y += origin.Y;
        unsafe {
            dc.DrawBitmap(&mask.bitmap, Some(&to_d2d_rect(dest)), opacity.clamp(0.0, 1.0),
                D2D1_INTERPOLATION_MODE_LINEAR, None, None);
        }
    }
}

impl Mask {
    fn bake(dc: &ID2D1DeviceContext, layout: &IDWriteTextLayout, radius: f32) -> Option<Self> {
        let sigma = radius.clamp(0.5, 64.0);
        let pad = (3.0 * sigma).ceil() + 3.0;
        unsafe {
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics).ok()?;
            let left = metrics.left.floor() - pad;
            let top = metrics.top.floor() - pad;
            let width = ((metrics.left + metrics.width).ceil() + pad - left) as u32;
            let height = ((metrics.top + metrics.height).ceil() + pad - top) as u32;
            let ink = surface(dc, width, height)?;
            let bitmap = surface(dc, width, height)?;
            let black = dc.CreateSolidColorBrush(&to_d2d_color(Color::rgb(0, 0, 0)), None).ok()?;
            let blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur).ok()?;
            blur.SetInput(0, &ink, true);
            blur.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT, &sigma.to_le_bytes()).ok()?;
            blur.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
                D2D1_PROPERTY_TYPE_ENUM, &D2D1_BORDER_MODE_HARD.0.to_le_bytes()).ok()?;
            let output = blur.GetOutput().ok()?;
            let rect = RectF::new(0.0, 0.0, width as f32, height as f32);

            // Finish and unbind each target even when Direct2D reports a deferred error.
            let saved_aa = dc.GetTextAntialiasMode();
            dc.SetTarget(&ink);
            dc.BeginDraw();
            dc.Clear(None);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_ALIASED);
            dc.DrawTextLayout(pt2(-left, -top), layout, &black, D2D1_DRAW_TEXT_OPTIONS_NO_SNAP);
            dc.SetTextAntialiasMode(saved_aa);
            let result = dc.EndDraw(None, None);
            dc.SetTarget(None::<&ID2D1Image>);
            result.ok()?;

            dc.SetTarget(&bitmap);
            dc.BeginDraw();
            dc.Clear(None);
            dc.DrawImage(&output, Some(&pt2(0.0, 0.0)), Some(&to_d2d_rect(rect)),
                D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            let result = dc.EndDraw(None, None);
            dc.SetTarget(None::<&ID2D1Image>);
            result.ok()?;
            let bounds = RectF::new(left, top + 1.0, rect.w, rect.h);
            Some(Self { bounds, bitmap })
        }
    }
}
}

use super::*;
use crate::player_layout::{FluidMeshConfig, FluidMode, FluidOverlay};
use sha2::{Digest, Sha256};
use std::rc::Rc;

struct Sample {
    artwork: String, hash: [u8; 32], pixels: Vec<u8>, width: u32, height: u32, palette: [Color; 6],
}
struct Cover {
    key: String, hash: [u8; 32], profile: [u32; 6], layers: Vec<ID2D1Bitmap1>, palette: [Color; 6],
    layer_brushes: Vec<ID2D1BitmapBrush1>,
    glows: Vec<ID2D1RadialGradientBrush>,
}
struct Surfaces {
    dc: ID2D1DeviceContext, targets: [ID2D1Bitmap1; 4], brush: ID2D1SolidColorBrush,
    size: (u32, u32),
}
#[derive(Default)]
pub(super) struct FluidMeshState {
    samples: Vec<Sample>, covers: Vec<Rc<Cover>>, surfaces: Option<Surfaces>,
    current: Option<Rc<Cover>>, previous: Option<Rc<Cover>>,
    previous_snapshot: Option<usize>,
    transition: f32, last_phase: Option<f32>, last_frame: Option<(f32, f32, FluidMeshConfig)>,
    shadows: [shadow::TextShadow; 2],
}
impl FluidMeshState {
    pub(super) fn release_gpu(&mut self) {
        self.surfaces = None; self.covers.clear(); self.current = None; self.previous = None; self.previous_snapshot = None;
        self.last_frame = None; self.last_phase = None; self.shadows = Default::default();
    }
    pub(super) fn capture(&mut self, artwork: &str, source: &DecodedArtworkCpu) {
        if source.width == 0 || source.height == 0 { return; }
        if self.samples.iter().any(|sample| sample.artwork == artwork) { return; }
        let width = 512;
        let height = (source.height as f32 * width as f32 / source.width as f32).round().clamp(1.0, 1024.0) as u32;
        let pixels = resample(&source.pixels, source.width, source.height, width, height);
        let small = resample(&source.pixels, source.width, source.height, 32, 32);
        let hash: [u8; 32] = Sha256::digest(&source.pixels).into();
        let palette = palette(&small);
        if self.samples.len() >= 24 { self.samples.remove(0); }
        self.samples.push(Sample { artwork: artwork.into(), hash, pixels, width, height, palette });
    }
}

fn resample(pixels: &[u8], width: u32, height: u32, out_w: u32, out_h: u32) -> Vec<u8> {
    let mut result = vec![0; (out_w * out_h * 4) as usize];
    for y in 0..out_h { for x in 0..out_w {
        let x0 = x * width / out_w; let x1 = ((x + 1) * width).div_ceil(out_w).min(width);
        let y0 = y * height / out_h; let y1 = ((y + 1) * height).div_ceil(out_h).min(height);
        let mut sum = [0u32; 4]; let mut count = 0;
        for sy in y0..y1 { for sx in x0..x1 {
            let i = ((sy * width + sx) * 4) as usize;
            for c in 0..4 { sum[c] += pixels[i + c] as u32; } count += 1;
        }}
        let i = ((y * out_w + x) * 4) as usize;
        for c in 0..4 { result[i + c] = (sum[c] / count.max(1)) as u8; }
    }}
    result
}

/// Quantized population clusters from an area-filtered 32x32 cover.
fn palette(pixels: &[u8]) -> [Color; 6] {
    let mut bins = [[0u32; 4]; 4096];
    let mut neutral = [0u32; 4];
    let mut neutral_bins = [[0u32; 4]; 16];
    for pixel in pixels.as_chunks::<4>().0 {
        let (r, g, b) = (pixel[2] as u32, pixel[1] as u32, pixel[0] as u32);
        for (v, channel) in neutral[..3].iter_mut().zip([r, g, b]) { *v += channel; }
        neutral[3] += 1;
        let max = r.max(g).max(b); let min = r.min(g).min(b);
        let luminance = ((r * 54 + g * 183 + b * 19) / 256) as usize;
        let neutral_bin = &mut neutral_bins[(luminance / 16).min(15)];
        for (v, channel) in neutral_bin[..3].iter_mut().zip([r, g, b]) { *v += channel; }
        neutral_bin[3] += 1;
        if max < 40 || max - min < 22 { continue; }
        let index = (((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4)) as usize;
        for (v, channel) in bins[index][..3].iter_mut().zip([r, g, b]) { *v += channel; }
        bins[index][3] += 1;
    }
    let mean = Color::rgb((neutral[0] / neutral[3].max(1)) as u8,
        (neutral[1] / neutral[3].max(1)) as u8, (neutral[2] / neutral[3].max(1)) as u8);
    let mut result = [mean; 6]; let mut count = 0;
    for slot in &mut result {
        let Some((index, bin)) = bins.iter().enumerate().max_by_key(|(_, bin)| bin[3]) else { break; };
        if bin[3] == 0 { break; }
        *slot = Color::rgb((bin[0] / bin[3]) as u8, (bin[1] / bin[3]) as u8, (bin[2] / bin[3]) as u8);
        bins[index] = [0; 4]; count += 1;
    }
    // Neutral artwork retains sampled luminance structure, so monochrome covers
    // can drift without adding an invented hue. Prefer non-dark populated bins.
    if count == 0 {
        let non_dark = neutral_bins.iter().skip(3).filter(|bin| bin[3] > 0).count();
        let mut occupied = [0usize; 16]; let mut occupied_count = 0;
        for (index, bin) in neutral_bins.iter().enumerate() {
            if bin[3] == 0 || (index < 3 && non_dark >= 4) { continue; }
            occupied[occupied_count] = index; occupied_count += 1;
        }
        let retained = occupied_count.min(6);
        for slot in 0..retained {
            let index = if retained > 1 { slot * (occupied_count - 1) / (retained - 1) } else { 0 };
            let bin = &neutral_bins[occupied[index]];
            let gray = ((bin[0] + bin[1] + bin[2]) / (bin[3] * 3)) as u8;
            result[count] = Color::rgb(gray, gray, gray); count += 1;
        }
    }
    for i in count..6 { if count > 0 { result[i] = result[i % count]; } }
    result
}

fn boosted(color: Color, saturation: f32) -> Color {
    let l = color.r * 0.2126 + color.g * 0.7152 + color.b * 0.0722;
    Color { r: (l + (color.r - l) * saturation).clamp(0.0, 1.0),
        g: (l + (color.g - l) * saturation).clamp(0.0, 1.0),
        b: (l + (color.b - l) * saturation).clamp(0.0, 1.0), a: 1.0 }
}

// A fixed source-color bound keeps white Fluid lyrics readable even above bright
// clouds. Convex blur/interpolation and source-over preserve this luminance bound.
fn readable_color(color: Color, gain: f32, saturation: f32) -> Color {
    let color = boosted(color, saturation);
    let mut color = Color { r: (color.r * gain).clamp(0.0, 1.0),
        g: (color.g * gain).clamp(0.0, 1.0), b: (color.b * gain).clamp(0.0, 1.0), a: 1.0 };
    fn luminance(color: Color, scale: f32) -> f32 {
        let linear = |v: f32| { let v = v * scale; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
        linear(color.r) * 0.2126 + linear(color.g) * 0.7152 + linear(color.b) * 0.0722
    }
    if luminance(color, 1.0) > 0.15 {
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..16 { let middle = (low + high) * 0.5; if luminance(color, middle) > 0.15 { high = middle; } else { low = middle; } }
        color.r *= low; color.g *= low; color.b *= low;
    }
    color
}

/// Baked source treatment: arithmetic RGB mean is the visual anchor, not WCAG luminance.
fn normalized_color(source: Color, mean: f32, saturation: f32) -> Color {
    let original_mean = (source.r + source.g + source.b) / 3.0;
    let max = source.r.max(source.g).max(source.b);
    let min = source.r.min(source.g).min(source.b);
    let mut color = if max - min < 0.035 {
        // Authorized cool neutral treatment for grayscale and missing artwork.
        Color { r: 0.62, g: 0.75, b: 1.0, a: 1.0 }
    } else {
        let boosted = boosted(source, saturation);
        let max = boosted.r.max(boosted.g).max(boosted.b).max(0.001);
        let min = boosted.r.min(boosted.g).min(boosted.b);
        let old_s = (max - min) / max;
        let desired_s = old_s.clamp(0.65, 0.85);
        let transform = |c: f32| if old_s < 0.001 { max } else { max * (1.0 - desired_s + desired_s * (c / max - (1.0 - old_s)) / old_s) };
        Color { r: transform(boosted.r), g: transform(boosted.g), b: transform(boosted.b), a: 1.0 }
    };
    let relative = ((original_mean - mean) / mean.max(0.05)).clamp(-1.0, 1.0);
    let target = (95.0 / (255.0 * 0.9)) * (1.0 + 0.20 * relative);
    let gain = target / ((color.r + color.g + color.b) / 3.0).max(0.001);
    color.r *= gain; color.g *= gain; color.b *= gain;
    let peak = color.r.max(color.g).max(color.b);
    if peak > 0.84 {
        let scale = 0.84 / peak;
        color.r *= scale; color.g *= scale; color.b *= scale;
        let compressed_mean = (color.r + color.g + color.b) / 3.0;
        let mix = ((target - compressed_mean) / (0.84 - compressed_mean).max(0.001)).clamp(0.0, 1.0);
        color.r += (0.84 - color.r) * mix; color.g += (0.84 - color.g) * mix; color.b += (0.84 - color.b) * mix;
    }
    color
}

fn sample_lightness(sample: &Sample) -> (f32, bool) {
    let mut sum = 0.0; let (mut min, mut max) = (1.0f32, 0.0f32);
    for pixel in sample.pixels.as_chunks::<4>().0 {
        let value = (pixel[0] as f32 + pixel[1] as f32 + pixel[2] as f32) / (3.0 * 255.0);
        sum += value; min = min.min(value); max = max.max(value);
    }
    (sum / (sample.width * sample.height).max(1) as f32, max - min < 0.035)
}

fn fallback_sample() -> Sample {
    let (width, height) = (96, 96);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height { for x in 0..width {
        let value = (80.0 + 45.0 * ((x as f32 / 95.0) * PI).sin() + 25.0 * ((y as f32 / 95.0) * PI * 2.0).cos()) as u8;
        pixels.extend_from_slice(&[value, value, value, 255]);
    }}
    let hash = Sha256::digest(&pixels).into();
    let palette = std::array::from_fn(|i| Color::rgb((55 + i * 27) as u8, (55 + i * 27) as u8, (55 + i * 27) as u8));
    Sample { artwork: "fluid:neutral-fallback".into(), hash, pixels, width: width as u32, height: height as u32, palette }
}

fn brightness_gain(index: usize, amplitude: f32) -> f32 {
    // Stable identities: brightness never pulses with beat or animation phase.
    1.0 + amplitude * [1.0, -1.0, 0.55, -0.65, 0.25, -0.25][index % 6]
}

fn surface(dc: &ID2D1DeviceContext, width: u32, height: u32) -> Option<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    unsafe { dc.CreateBitmap(D2D_SIZE_U { width, height }, None, 0, &props).ok() }
}

fn bake_profile(config: &FluidMeshConfig) -> [u32; 6] {
    [config.fluid_mode as u32, config.base_width, config.blur_sigma_ratio.to_bits(),
        config.blur_radius.to_bits(), config.saturation_boost.to_bits(), config.brightness_variation.to_bits()]
}

fn prepare(dc: &ID2D1DeviceContext, sample: &Sample, key: String, config: &FluidMeshConfig) -> Option<Cover> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
        dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    let width = config.base_width;
    let height = (sample.height as f32 * width as f32 / sample.width as f32).round().clamp(1.0, 1024.0) as u32;
    let source_pixels = resample(&sample.pixels, sample.width, sample.height, width, height);
    let blur = unsafe { dc.CreateEffect(&CLSID_D2D1GaussianBlur).ok()? };
    let (mean, flat) = sample_lightness(sample);
    let mut layers = Vec::with_capacity(4);
    for index in 0..4 {
        let mut pixels = source_pixels.clone();
        let gain = brightness_gain(index, config.brightness_variation);
        for (position, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let source = Color::rgb(pixel[2], pixel[1], pixel[0]);
            if config.fluid_mode == FluidMode::Layers {
                // Preserve cover structure without normalization or a global luminance cap.
                let color = boosted(source, config.saturation_boost);
                pixel[0] = (color.b * 255.0) as u8; pixel[1] = (color.g * 255.0) as u8; pixel[2] = (color.r * 255.0) as u8;
                continue;
            }
            let color = normalized_color(source, mean, config.saturation_boost);
            let spatial = if flat {
                let x = (position % width as usize) as f32 / width as f32;
                let y = (position / width as usize) as f32 / height as f32;
                1.0 + 0.20 * ((x * PI * 2.0).sin() + (y * PI * 2.0).cos())
            } else { 1.0 };
            let color = readable_color(color, gain * spatial, 1.0);
            pixel[0] = (color.b * 255.0) as u8; pixel[1] = (color.g * 255.0) as u8; pixel[2] = (color.r * 255.0) as u8;
        }
        let source = unsafe { dc.CreateBitmap(D2D_SIZE_U { width, height },
            Some(pixels.as_ptr().cast()), width * 4, &props).ok()? };
        let bitmap = surface(dc, width, height)?;
        unsafe {
            blur.SetInput(0, &source, true);
            let sigma = if config.fluid_mode == FluidMode::Layers { width as f32 * config.blur_sigma_ratio } else { config.blur_radius };
            blur.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &sigma.to_le_bytes()).ok()?;
            blur.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes()).ok()?;
            dc.SetTarget(&bitmap); dc.BeginDraw(); dc.Clear(None);
            dc.DrawImage(&blur.GetOutput().ok()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            let result = dc.EndDraw(None, None); dc.SetTarget(None::<&ID2D1Image>); result.ok()?;
            blur.SetInput(0, None::<&ID2D1Image>, true);
        }
        layers.push(bitmap);
    }
    let mut layer_brushes = Vec::with_capacity(layers.len());
    for bitmap in &layers {
        let properties = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
        layer_brushes.push(unsafe { dc.CreateBitmapBrush(bitmap, Some(&properties), None).ok()? });
    }
    let palette = std::array::from_fn(|i| readable_color(normalized_color(sample.palette[i], mean, config.saturation_boost), brightness_gain(i, config.brightness_variation), 1.0));
    let mut glows = Vec::with_capacity(6);
    for color in palette {
        let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: to_d2d_color(color) },
            D2D1_GRADIENT_STOP { position: (0.50 - config.blur_radius / 120.0).clamp(0.15, 0.48), color: to_d2d_color(color.with_alpha(0.85)) },
            D2D1_GRADIENT_STOP { position: 1.0, color: to_d2d_color(color.with_alpha(0.0)) }];
        let stops = unsafe { ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()? };
        glows.push(unsafe { dc.CreateRadialGradientBrush(&D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: pt2(0.0, 0.0), gradientOriginOffset: pt2(0.0, 0.0), radiusX: 1.0, radiusY: 1.0 }, None, &stops).ok()? });
    }
    Some(Cover { key, hash: sample.hash, profile: bake_profile(config), layers, layer_brushes, palette, glows })
}

fn render(surfaces: &Surfaces, target: usize, cover: &Cover, phase: f32, config: &FluidMeshConfig, light_mix: f32) -> Option<()> {
    let dc = &surfaces.dc; let (w, h) = (surfaces.size.0 as f32, surfaces.size.1 as f32);
    let overlay = FluidOverlay { mix: std::array::from_fn(|i| config.dark_overlay.mix[i] + (config.light_overlay.mix[i] - config.dark_overlay.mix[i]) * light_mix),
        opacity: config.dark_overlay.opacity + (config.light_overlay.opacity - config.dark_overlay.opacity) * light_mix,
        brightness: config.dark_overlay.brightness + (config.light_overlay.brightness - config.dark_overlay.brightness) * light_mix };
    let full = D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h };
    unsafe {
        dc.SetTarget(&surfaces.targets[target]); dc.SetTransform(&Matrix3x2::identity()); dc.BeginDraw();
        let base = readable_color(cover.palette[0].lerp(cover.palette[3], 0.5), 1.0, 1.0);
        dc.Clear(Some(&to_d2d_color(base)));
        match config.fluid_mode {
            FluidMode::Layers => {
                let size = cover.layers[0].GetSize();
                for i in 0..config.layer_count {
                    let index = i as usize;
                    let i = i as f32;
                    let angle = phase * config.drift_speed * 2.0 * PI / config.layer_rotation_seconds[index] + i * 1.7;
                    let (sin, cos) = angle.sin_cos();
                    let scale = (w / size.width).max(h / size.height) * config.layer_scales[index];
                    let cx = w * (0.5 + 0.10 * config.drift_amplitude * angle.cos()); let cy = h * (0.5 + 0.12 * config.drift_amplitude * (angle + i).sin());
                    let brush = &cover.layer_brushes[index];
                    brush.SetTransform(&Matrix3x2 { M11: cos * scale, M12: sin * scale, M21: -sin * scale, M22: cos * scale,
                        M31: cx - (cos * size.width - sin * size.height) * scale * 0.5,
                        M32: cy - (sin * size.width + cos * size.height) * scale * 0.5 });
                    // Clamp source edges through rotation; exactly the configured layers, no extra underlay.
                    brush.SetOpacity(config.layer_opacities[index]);
                    dc.FillRectangle(&full, brush);
                }
                dc.SetTransform(&Matrix3x2::identity());
                // Constant color treatment; no audio energy enters this renderer.
                let brightness = (config.brightness * overlay.brightness).clamp(0.0, 1.0);
                let brush = &surfaces.brush; brush.SetColor(&to_d2d_color(Color::rgba(0, 0, 0, 1.0 - brightness)));
                dc.FillRectangle(&full, brush);
                brush.SetColor(&D2D1_COLOR_F { r: overlay.mix[0], g: overlay.mix[1], b: overlay.mix[2], a: overlay.opacity }); dc.FillRectangle(&full, brush);
            },
            FluidMode::Blobs => {
                for (i, brush) in cover.glows.iter().enumerate().take(config.blob_count as usize) {
                    let p = phase * config.drift_speed * 2.0 * PI / (10.5 + i as f32 * 0.8) + i as f32 * 2.4;
                    let cx = w * (0.5 + 0.42 * config.drift_amplitude * p.cos()); let cy = h * (0.5 + 0.42 * config.drift_amplitude * (p + i as f32 * 0.7).sin());
                    let radius = w.max(h) * (0.36 + config.blur_radius / 160.0);
                    // The gradient is tinted with a retained brush transform and constant scene opacity.
                    brush.SetCenter(pt2(cx, cy)); brush.SetRadiusX(radius); brush.SetRadiusY(radius * 0.88);
                    dc.FillEllipse(&D2D1_ELLIPSE { point: pt2(cx, cy), radiusX: radius, radiusY: radius * 0.88 }, brush);
                }
                let brush = &surfaces.brush; brush.SetColor(&to_d2d_color(Color::rgba(0, 0, 0, 1.0 - (config.brightness * overlay.brightness).clamp(0.0, 1.0))));
                dc.FillRectangle(&full, brush);
                brush.SetColor(&D2D1_COLOR_F { r: overlay.mix[0], g: overlay.mix[1], b: overlay.mix[2], a: overlay.opacity }); dc.FillRectangle(&full, brush);
            },
        }
        let result = dc.EndDraw(None, None); dc.SetTarget(None::<&ID2D1Image>); result.ok()?;
    }
    Some(())
}

impl D2DRenderer {
    pub(crate) fn draw_fluid_lyric_shadow(
        &self, slot: usize, layout: &IDWriteTextLayout, x: f32, y: f32, radius: f32, opacity: f32,
    ) {
        let mut state = self.fluid_mesh.borrow_mut();
        let FluidMeshState { surfaces, shadows, .. } = &mut *state;
        if let Some(surfaces) = surfaces {
            shadows[slot.min(1)].draw(&self.dc, &surfaces.dc, layout, pt2(x, y), radius, opacity);
        }
    }

    /// Retained allocation identities for render-fixture checks, never production UI.
    #[doc(hidden)]
    pub fn fluid_mesh_surface_identities(&self) -> Option<[usize; 3]> {
        let state = self.fluid_mesh.borrow();
        state.surfaces.as_ref().map(|surfaces| [surfaces.targets[0].as_raw() as usize,
            surfaces.targets[1].as_raw() as usize, surfaces.brush.as_raw() as usize])
    }

    pub fn draw_fluid_mesh_bg(&mut self, rect: RectF, artwork_key: Option<&str>, cache_key: Option<&str>, phase: f32, animation_active: bool, config: &FluidMeshConfig) -> bool {
        if rect.w <= 1.0 || rect.h <= 1.0 { return false; }
        let config = config.sanitized();
        let animation_active = animation_active && config.enabled && config.drift_speed > 0.0;
        let mut state = self.fluid_mesh.borrow_mut();
        let size = (((rect.w * self.dpi_scale / 4.0).ceil() as u32).max(1), ((rect.h * self.dpi_scale / 4.0).ceil() as u32).max(1));
        if state.surfaces.as_ref().is_none_or(|surface| surface.size != size) {
            let Some(dc) = (unsafe { self.dc.GetDevice().ok().and_then(|device| device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).ok()) }) else { return false; };
            let Some(a) = surface(&dc, size.0, size.1) else { return false; };
            let Some(b) = surface(&dc, size.0, size.1) else { return false; };
            let Some(c) = surface(&dc, size.0, size.1) else { return false; };
            let Some(d) = surface(&dc, size.0, size.1) else { return false; };
            let Some(brush) = (unsafe { dc.CreateSolidColorBrush(&to_d2d_color(Color::rgb(0, 0, 0)), None).ok() }) else { return false; };
            state.surfaces = Some(Surfaces { dc, targets: [a, b, c, d], brush, size }); state.last_frame = None;
            state.shadows = Default::default();
            // Resizing recreates surfaces, so resume against the retained source cover.
            state.previous_snapshot = None;
        }
        let artwork = artwork_key.filter(|artwork| state.samples.iter().any(|sample| sample.artwork == *artwork)).unwrap_or("fluid:neutral-fallback");
        let cache_key = if artwork == "fluid:neutral-fallback" { None } else { cache_key };
        if artwork == "fluid:neutral-fallback" && !state.samples.iter().any(|sample| sample.artwork == artwork) {
            if state.samples.len() >= 24 { state.samples.remove(0); }
            state.samples.push(fallback_sample());
        }
        {
            if let Some(sample) = state.samples.iter().find(|sample| sample.artwork == artwork) {
                let matches_key = |cover: &Cover| cache_key.map_or_else(|| cover.hash == sample.hash, |key| cover.key == key);
                let profile = bake_profile(&config);
                if !state.current.as_ref().is_some_and(|cover| matches_key(cover) && cover.profile == profile) {
                    let found = state.covers.iter().find(|cover| matches_key(cover) && cover.profile == profile).cloned();
                    let cover = found.or_else(|| {
                        let key = cache_key.map(str::to_owned).unwrap_or_else(|| sample.hash.iter().map(|b| format!("{b:02x}")).collect());
                        prepare(&state.surfaces.as_ref()?.dc, sample, key, &config).map(Rc::new)
                    });
                    if let Some(cover) = cover {
                        if animation_active && state.previous.is_some() && state.last_frame.is_some() {
                            // Preserve the displayed mix if another song arrives during a fade.
                            // Ping-pong snapshots avoid sampling from the active render target.
                            let index = if state.previous_snapshot == Some(2) { 3 } else { 2 };
                            let surfaces = state.surfaces.as_ref().unwrap();
                            unsafe {
                                let dc = &surfaces.dc;
                                dc.SetTarget(&surfaces.targets[index]); dc.BeginDraw(); dc.Clear(None);
                                dc.DrawBitmap(&surfaces.targets[state.previous_snapshot.unwrap_or(1)], None, 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                                dc.DrawBitmap(&surfaces.targets[0], None, state.transition / 0.7, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                                let result = dc.EndDraw(None, None); dc.SetTarget(None::<&ID2D1Image>);
                                if result.is_err() { return false; }
                            }
                            state.previous_snapshot = Some(index);
                        } else { state.previous_snapshot = None; }
                        state.previous = state.current.take(); state.current = Some(cover.clone()); state.transition = if state.previous.is_some() { 0.0 } else { 0.7 };
                        if !animation_active { state.transition = 0.7; state.previous = None; state.previous_snapshot = None; }
                        if !state.covers.iter().any(|entry| Rc::ptr_eq(entry, &cover)) {
                            if state.covers.len() >= 16 { state.covers.remove(0); } state.covers.push(cover);
                        }
                        state.last_frame = None;
                    }
                }
            }
        }
        let dt = if animation_active { state.last_phase.map_or(0.0, |last| (phase - last).clamp(0.0, 0.1)) } else { 0.0 }; state.last_phase = Some(phase);
        state.transition = (state.transition + dt).min(0.7);
        if state.transition >= 0.7 - 0.00001 { state.transition = 0.7; state.previous = None; state.previous_snapshot = None; }
        let Some(current) = state.current.clone() else {
            drop(state); self.fill_rect(rect, self.theme.bg_base); return true;
        };
        let signature = (phase, self.theme.light_mix, config);
        let changed = state.last_frame != Some(signature) || (state.previous.is_some() && dt > 0.0);
        let surfaces = state.surfaces.as_ref().unwrap();
        if changed {
            if render(surfaces, 0, &current, phase, &config, self.theme.light_mix).is_none() { return false; }
            if let Some(previous) = &state.previous {
                if state.previous_snapshot.is_none() && render(surfaces, 1, previous, phase, &config, self.theme.light_mix).is_none() { return false; }
            }
        }
        unsafe {
            if state.previous.is_some() { self.dc.DrawBitmap(&surfaces.targets[state.previous_snapshot.unwrap_or(1)], Some(&to_d2d_rect(rect)), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None); }
            self.dc.DrawBitmap(&surfaces.targets[0], Some(&to_d2d_rect(rect)), if state.previous.is_some() { state.transition / 0.7 } else { 1.0 }, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
        }
        state.last_frame = Some(signature);
        drop(state);
        if changed { self.mesh_aurora_bake_seq = self.mesh_aurora_bake_seq.wrapping_add(1); }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_preparation_preserves_cover_lightness_and_invalidates_changed_bakes() {
        for value in [0u8, 24, 128, 240, 255] {
            let color = boosted(Color::rgb(value, value, value), 1.4);
            assert!((color.r - value as f32 / 255.0).abs() < 0.00001);
            assert!((color.g - color.r).abs() < 0.00001);
            assert!((color.b - color.r).abs() < 0.00001);
        }
        let config = FluidMeshConfig::default();
        for changed in [FluidMeshConfig { base_width: 256, ..config },
            FluidMeshConfig { blur_sigma_ratio: 0.05, ..config },
            FluidMeshConfig { fluid_mode: FluidMode::Blobs, ..config }] {
            assert_ne!(bake_profile(&config), bake_profile(&changed));
        }
        assert_eq!(config.base_width as f32 * config.blur_sigma_ratio, 5.12);
    }

    #[test]
    fn fixed_cloud_brightness_preserves_hue_and_bounds_dark_luminance() {
        let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        for source in [Color::rgb(255, 255, 255), Color::rgb(255, 40, 20), Color::rgb(25, 70, 255)] {
            for index in 0..6 {
                let color = readable_color(source, brightness_gain(index, 0.6), 2.0);
                let l = linear(color.r) * 0.2126 + linear(color.g) * 0.7152 + linear(color.b) * 0.0722;
                assert!(l <= 0.15001);
            }
        }
        assert!(brightness_gain(0, 0.28) > brightness_gain(1, 0.28));
        assert_eq!(brightness_gain(0, 0.0), 1.0);
    }

    #[test]
    fn normalization_lifts_dark_compresses_bright_and_keeps_monochrome_tiers() {
        let average = |c: Color| (c.r + c.g + c.b) / 3.0;
        let dark = normalized_color(Color::rgb(2, 4, 12), 6.0 / 255.0, 1.55);
        let bright = normalized_color(Color::rgb(220, 230, 255), 235.0 / 255.0, 1.55);
        assert!(average(dark) > 0.30);
        assert!(average(bright) < 0.50);
        for value in [0, 80, 255] {
            let gray = normalized_color(Color::rgb(value, value, value), value as f32 / 255.0, 1.55);
            assert!(gray.b > gray.g && gray.g > gray.r);
            let tiers = [0, 1, 2].map(|i| average(readable_color(gray, brightness_gain(i, 0.28), 1.0)));
            assert!((tiers[0] - tiers[1]).abs() > 0.05);
            assert!((tiers[2] - tiers[1]).abs() > 0.05);
        }
        let fallback = fallback_sample();
        assert_eq!(fallback.pixels.len(), 96 * 96 * 4);
        assert!(sample_lightness(&fallback).0 > 0.1);
        assert!(fallback.palette.iter().any(|c| average(*c) > 0.1));
    }

    #[test]
    fn area_sample_averages_pixels_and_palette_discards_dark_gray() {
        let mut pixels = Vec::new();
        for _ in 0..512 { pixels.extend_from_slice(&[24, 24, 24, 255]); }
        for _ in 0..256 { pixels.extend_from_slice(&[24, 32, 230, 255]); }
        for _ in 0..256 { pixels.extend_from_slice(&[230, 40, 25, 255]); }
        let colors = palette(&pixels);
        assert!(colors.iter().all(|c| (c.r - c.b).abs() > 0.5));
        assert!(colors.iter().any(|c| c.r > 0.8));
        assert!(colors.iter().any(|c| c.b > 0.8));
        let sample = resample(&[0, 0, 0, 255, 200, 100, 80, 255], 2, 1, 1, 1);
        assert_eq!(sample, [100, 50, 40, 255]);
    }

    #[test]
    fn monochrome_cover_does_not_invent_hues() {
        let mut pixels = Vec::new();
        for gray in [0u8, 255].into_iter().cycle().take(1024) { pixels.extend_from_slice(&[gray, gray, gray, 255]); }
        for color in palette(&pixels) {
            assert_eq!(color.r, color.g); assert_eq!(color.g, color.b);
        }
        let colors = palette(&pixels);
        assert!(colors.iter().any(|color| color.r < 0.1));
        assert!(colors.iter().any(|color| color.r > 0.9));
    }

    #[test]
    fn content_hash_reuses_cover_identity_across_urls() {
        let artwork = DecodedArtworkCpu { pixels: [20, 30, 230, 255].repeat(32 * 32),
            width: 32, height: 32, palette: [Color::rgb(230, 30, 20); 4] };
        let mut state = FluidMeshState::default();
        state.capture("track-one", &artwork); state.capture("track-two", &artwork);
        assert_eq!(state.samples[0].hash, state.samples[1].hash);
        assert_eq!(state.samples[0].width, 512);
        assert_eq!(state.samples[0].palette, state.samples[1].palette);
        state.capture("track-one", &artwork); assert_eq!(state.samples.len(), 2);
    }

    #[test]
    fn gpu_targets_survive_drift_pause_and_album_crossfade() {
        let (hwnd, mut renderer) = super::super::tests::artwork_working_set_test_renderer();
        for (key, color) in [("red", [20, 30, 230, 255]), ("red-alias", [20, 30, 230, 255]), ("blue", [230, 30, 20, 255]), ("green", [20, 230, 30, 255])] {
            assert!(renderer.upload_decoded_artwork(key.into(), DecodedArtworkCpu {
                pixels: color.repeat(32 * 32), width: 32, height: 32, palette: [Color::rgb(230, 30, 20); 4],
            }, true));
        }
        let mut monochrome = Vec::with_capacity(32 * 32 * 4);
        for y in 0..32 { for x in 0..32 {
            let gray = if (x + y) % 32 < 16 { 0 } else { 255 };
            monochrome.extend_from_slice(&[gray, gray, gray, 255]);
        }}
        assert!(renderer.upload_decoded_artwork("monochrome".into(), DecodedArtworkCpu {
            pixels: monochrome, width: 32, height: 32, palette: [Color::rgb(128, 128, 128); 4],
        }, true));
        let rect = RectF::new(0.0, 0.0, 320.0, 240.0);
        let mut config = FluidMeshConfig::default();
        let draw = |renderer: &mut D2DRenderer, key: &str, phase, config: &FluidMeshConfig| {
            renderer.begin_draw(renderer.theme().bg_base);
            assert!(renderer.draw_fluid_mesh_bg(rect, Some(key), None, phase, true, config));
            renderer.end_draw_and_present(false);
            renderer.readback_backbuffer_bgra().unwrap().2
        };
        for mode in [FluidMode::Layers, FluidMode::Blobs] {
            config.fluid_mode = mode;
            draw(&mut renderer, "red", 0.0, &config);
            let identities = renderer.fluid_mesh_surface_identities().unwrap();
            for tick in 1..30 { draw(&mut renderer, "red", tick as f32 / 30.0, &config); }
            assert_eq!(renderer.fluid_mesh_surface_identities(), Some(identities));
            let first = draw(&mut renderer, "red", 1.0, &config);
            let second = draw(&mut renderer, "red", 1.0, &config);
            assert_eq!(first, second, "paused frame must be identical");
            draw(&mut renderer, "red-alias", 1.0, &config);
            assert_eq!(renderer.fluid_mesh.borrow().covers.iter().filter(|cover| cover.hash == renderer.fluid_mesh.borrow().samples[0].hash
                && cover.profile == bake_profile(&config)).count(), 1);
            draw(&mut renderer, "blue", 1.0, &config);
            assert_eq!(renderer.fluid_mesh.borrow().transition, 0.0);
            for tick in 1..=7 { draw(&mut renderer, "blue", 1.0 + tick as f32 * 0.1, &config); }
            assert!((renderer.fluid_mesh.borrow().transition - 0.7).abs() < 0.0001);
            assert_eq!(renderer.fluid_mesh_surface_identities(), Some(identities));
            assert_eq!(renderer.fluid_mesh.borrow().surfaces.as_ref().unwrap().size, (80, 60));
            draw(&mut renderer, "red", 1.7, &config);
            draw(&mut renderer, "red", 1.8, &config);
            let before = draw(&mut renderer, "red", 1.9, &config);
            let interrupted = draw(&mut renderer, "green", 1.9, &config);
            assert!(renderer.fluid_mesh.borrow().previous_snapshot.is_some());
            assert!(before.iter().zip(interrupted).all(|(a, b)| a.abs_diff(b) <= 2), "rapid switch must preserve displayed mix within 8-bit interpolation rounding");
            assert_eq!(renderer.fluid_mesh_surface_identities(), Some(identities));
        }
        draw(&mut renderer, "monochrome", 2.0, &config);
        for tick in 1..=8 { draw(&mut renderer, "monochrome", 2.0 + tick as f32 * 0.1, &config); }
        let first = draw(&mut renderer, "monochrome", 3.0, &config);
        let second = draw(&mut renderer, "monochrome", 4.0, &config);
        assert_ne!(first, second, "varied grayscale cover must still produce visibly drifting blobs");
        assert!(second.as_chunks::<4>().0.iter().any(|pixel| pixel[0] > pixel[1] && pixel[1] > pixel[2]), "grayscale cover uses the authorized gray-blue treatment");
        config.enabled = false;
        let static_draw = |renderer: &mut D2DRenderer, key: &str, config: &FluidMeshConfig| {
            renderer.begin_draw(renderer.theme().bg_base);
            assert!(renderer.draw_fluid_mesh_bg(rect, Some(key), None, 4.0, false, config));
            renderer.end_draw_and_present(false); renderer.readback_backbuffer_bgra().unwrap().2
        };
        let red = static_draw(&mut renderer, "red", &config);
        let blue = static_draw(&mut renderer, "blue", &config);
        assert_ne!(red, blue, "static song switches must immediately show the new cover colors");
        assert_eq!(blue, static_draw(&mut renderer, "blue", &config));
        config.enabled = true;
        let paused_red = static_draw(&mut renderer, "red", &config);
        assert_ne!(blue, paused_red, "paused song switches must not retain stale cover colors");
        assert_eq!(paused_red, static_draw(&mut renderer, "red", &config));
        assert!(renderer.fluid_mesh.borrow().previous.is_none());
        let failed_art = static_draw(&mut renderer, "missing-or-failed-art", &config);
        assert!(failed_art.as_chunks::<4>().0.iter().any(|pixel| pixel[0] > 40 && pixel[0] > pixel[2]));
        let fallback_identity = renderer.fluid_mesh.borrow().current.clone().unwrap();
        renderer.begin_draw(renderer.theme().bg_base);
        assert!(renderer.draw_fluid_mesh_bg(rect, None, None, 4.0, false, &config));
        renderer.end_draw_and_present(false);
        assert!(Rc::ptr_eq(&fallback_identity, renderer.fluid_mesh.borrow().current.as_ref().unwrap()));
        assert_eq!(failed_art, renderer.readback_backbuffer_bgra().unwrap().2);
        assert_eq!(renderer.total_d2d_end_draw_errors(), 0);
        drop(renderer);
        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd); }
    }
}
