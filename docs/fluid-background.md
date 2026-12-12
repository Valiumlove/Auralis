# Fluid background tuning

Fluid defaults to `layers`. Create `fluid.json` beside `Auralis.exe`, or set `AURALIS_FLUID_CONFIG` to an external JSON file. Restart Auralis after editing; no recompilation is needed. The external file contains the background configuration object directly, not an entire player preset. Missing fields use defaults. Only Fluid consumes these settings. The older adjacent filename `fluid-background.json` remains supported when `fluid.json` is absent.

```json
{
  "fluid_mode": "layers",
  "enabled": true,
  "layer_count": 3,
  "base_width": 128,
  "blur_sigma_ratio": 0.04,
  "layer_scales": [0.95, 1.35, 1.7, 1.7],
  "layer_rotation_seconds": [60.0, -36.0, 44.0, -52.0],
  "layer_opacities": [1.0, 0.55, 0.45, 0.35],
  "blob_count": 6,
  "drift_speed": 1.0,
  "blur_radius": 10.0,
  "saturation_boost": 1.4,
  "brightness_variation": 0.28,
  "drift_amplitude": 1.3,
  "brightness": 1.0,
  "dark_overlay": { "mix": [0, 0, 0], "opacity": 0.0, "brightness": 1.0 },
  "light_overlay": { "mix": [1, 1, 1], "opacity": 0.60, "brightness": 1.0 }
}
```

The embedded preset stores this same object under `fluid_mesh` in `assets/presets/player/fluid.json`. Its layout fields are independent and are unchanged by background tuning.

Layers retain cover luminance structure without brightness normalization. Gaussian sigma is `base_width * blur_sigma_ratio`: the defaults give 5.12 pixels, and 0.04–0.05 gives 5.12–6.4 pixels at width 128. A layer scale of 1.0 means the unrotated cover just fills the viewport; the first three array entries are used by the default three layers. Positive rotation periods mean clockwise, negative periods counterclockwise. `drift_speed` multiplies animation speed, so the listed periods apply at 1.0. The fourth array entry is reserved for `layer_count: 4`; supply four numbers even when using three layers.

`fluid_mode` also accepts `blobs`. `enabled: false` freezes the background. Both modes retain quarter-resolution rendering, cached cover preparation, and an approximately 700ms transition. `brightness_variation` applies to blobs; it does not introduce brightness differences into cover layers. Dark overlay opacity defaults to zero so the whole cover background is not dimmed. Light mode retains 60% white mixing. Existing local lyric contrast protection handles bright background areas.

Allowed ranges: `layer_count` 3–4, `base_width` 32–512, `blur_sigma_ratio` 0–0.25, each `layer_scales` value 0.5–4, each signed `layer_rotation_seconds` value -600–600 with absolute value at least 10 (smaller values fall back to that layer's default), each `layer_opacities` value 0–1, `blob_count` 5–6, `drift_speed` 0–4, `blur_radius` 2–48 (blobs), `saturation_boost` 0–3, `brightness_variation` 0–0.6 (blobs), `drift_amplitude` 0–2, `brightness` 0–2. Overlay RGB components and opacity are 0–1, overlay brightness is 0–2.

For testing only, `AURALIS_TEST_FLUID_MODE=layers` or `blobs` overrides the JSON mode at startup. This is absent from the settings page.
