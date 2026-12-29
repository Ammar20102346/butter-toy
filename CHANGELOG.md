# Changelog

All notable changes to Butter Toy are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions use
[Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-12-29

First public release.

### Added

- Tall, lengthwise 3D butter stick rendered with Cairo vectors into `wl_shm` buffers on a
  transparent `zwlr_layer_shell_v1` overlay layer (Hyprland/Wayland).
- Three built-in skins: **Classic stick** (kawaii face), **Minimal** (no face, embossed top
  ridges) and **Melty stick** (slumped, pooling at the bottom).
- Soft-body physics with squash/stretch, shear, bend, bow, directional thumb dent and
  kneading pinch + bulge ring; all settle to exact zero and stop rendering.
- Interactions: poke/press, knead, grab/drag, throw with pointer velocity, mid-air catch,
  fast hover slap on grounded butter, soft wall/floor bounces, jelly rebound wobble.
- Holding locks the orientation to the grabbed tilt; free spin returns on throw.
- Wide, tapered melted-butter smear ribbon trailing behind fast whirled movement
  (fixed 24-slot pool, samples live ~0.16–0.22 s).
- Forgiving touch halo around the silhouette (`hit_margin`, default 40 px ≈ 1 cm on a 27″
  1440p monitor) for pressing, catching, right-click and the grab cursor.
- On-demand and persistent modes, single-instance toggle, resting nook with auto-tuck,
  right-click context menu, persisted skin/mute/mode.
- Synthesized short, quiet squish/stretch/impact effects over `libpulse-simple`; lazy audio
  thread; mute remembered.
- Dynamic input regions shaped to the deformed butter plus halo; clicks outside pass
  through; keyboard focus is never taken.
- HiDPI (2× tested) and multi-monitor-friendly output handling; clean exit on output removal.
- CLI/control socket (`toggle`, `summon`, `hide`, `skin`, `mute`, `mode`, `status`, `quit`),
  offline `preview` renderer, 42 automated tests, README with real measurements, CI.
