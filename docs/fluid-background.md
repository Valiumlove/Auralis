# Fluid background tuning

Fluid defaults to `blobs`. To adjust it without recompiling, create `fluid-background.json` beside `Auralis.exe`, or set `AURALIS_FLUID_CONFIG` to an external JSON file. Restart Auralis after editing. This file contains the background configuration object directly, not an entire player preset. Missing fields use defaults. It affects Fluid only.

```json
{
  "fluid_mode": "blobs",
  "enabled": true,
  "layer_count": 3,
  "blob_count": 6,
  "drift_speed": 1.0,
  "blur_radius": 10.0,
  "saturation_boost": 1.55,
  "brightness_variation": 0.28,
  "drift_amplitude": 1.3,
  "brightness": 1.0,
  "dark_overlay": { "mix": [0, 0, 0], "opacity": 0.10, "brightness": 1.0 },
  "light_overlay": { "mix": [1, 1, 1], "opacity": 0.60, "brightness": 1.0 }
}
```

`fluid_mode` accepts `layers` or `blobs`. `enabled: false` freezes the background. Allowed ranges: `layer_count` 3–4, `blob_count` 5–6, `drift_speed` 0–4, `blur_radius` 2–48, `saturation_boost` 0–3, `brightness_variation` 0–0.6, `drift_amplitude` 0–2, `brightness` 0–2. Overlay RGB components and opacity are 0–1, overlay brightness is 0–2. Extreme custom values can change text contrast. Cover normalization bounds saturation and brightness, so higher settings can plateau.

For testing only, `AURALIS_TEST_FLUID_MODE=layers` or `blobs` overrides the JSON mode at startup. This is absent from the settings page.

Player geometry is separate, in `assets/presets/player/fluid.json`: `cover_y_ratio` is 0.11, `lyric_x_start_ratio` is 0.53 and `lyric_column_width_ratio` is 0.39. These embedded layout parameters require rebuilding.
