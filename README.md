# Butter Toy

[![CI](https://github.com/Ammar20102346/butter-toy/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Ammar20102346/butter-toy/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Ammar20102346/butter-toy?color=FFD35C)](https://github.com/Ammar20102346/butter-toy/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-FFD35C.svg)](LICENSE)
![Platform: Wayland + Hyprland](https://img.shields.io/badge/platform-Wayland%20%2B%20Hyprland-5E81AC.svg)
![Rust](https://img.shields.io/badge/Rust-1.80%2B-DEA584.svg?logo=rust&logoColor=white)
![No GPU / no Electron](https://img.shields.io/badge/GPU-none%20(software%20wl__shm)-4C9A6A.svg)

![Butter Toy banner](docs/banner.png)

A soft, squishy **3D butter stick** that lives on your Hyprland desktop. A tall, elongated
rectangular block of butter with three visible faces — poke it, knead it, bend it, catch it
in the air, throw it, watch it jiggle like jelly and smear melted butter when you whirl it
quickly. It rests nearly invisibly at ~11 MB RAM and **0 % idle CPU**.

![Butter Toy demo: rise, tap jiggle, knead/whirl with butter smear, skin switch, melty whirl](docs/demo.gif)

*Real frames rendered by the app's own simulation and Cairo renderer — not a mockup.
Prefer video? [docs/demo.mp4](docs/demo.mp4).*

## Quick start

```sh
git clone https://github.com/Ammar20102346/butter-toy.git
cd butter-toy
make install                 # ~/.local/bin/butter-toy + icon, desktop entry, docs
~/.local/bin/butter-toy toggle
```

Then bind one key in Hyprland (Lua config, Hyprland 0.53+):

```lua
hl.bind("SUPER + B", hl.dsp.exec_cmd("~/.local/bin/butter-toy toggle"))
```

or legacy `hyprland.conf`:

```ini
bind = SUPER, B, exec, ~/.local/bin/butter-toy toggle
```

Butter Toy does **not** touch your Hyprland config. Right-click the butter for skins,
sound, mode, hide/tuck and quit. Read on for persistent mode, config, measurements and
removal.

**Arch dependencies:** `rust cargo wayland wayland-protocols cairo fontconfig freetype2 ttf-dejavu libpulse pkgconf gcc make`
(see the [requirements table](#requirements) for Debian/Ubuntu names and details).

<details>
<summary><strong>Contents</strong></summary>

- [Gallery](#gallery)
- [Why native Rust instead of Quickshell?](#why-native-rust-instead-of-quickshell)
- [Features](#features)
- [Requirements](#requirements)
- [Build and test](#build-and-test)
- [Install](#install)
- [Hyprland keybinding and configuration](#hyprland-keybinding-and-configuration)
- [Choosing a mode](#choosing-a-mode)
- [Controls while playing](#controls-while-playing)
- [Skins](#skins)
- [Sound and mute](#sound-and-mute)
- [Configuration](#configuration)
- [Performance and resource usage](#performance-and-resource-usage)
- [Testing](#testing)
- [Limitations and honest notes](#limitations-and-honest-notes)
- [Contributing](#contributing)
- [Removal](#removal)
- [Project layout](#project-layout)

</details>

## Gallery

![Three built-in skins](docs/skins.png)

*Built-in skins: **Classic stick** (kawaii face), **Minimal** (no face, embossed ridges),
**Melty stick** (softer, slumped variation). Rendered by `butter-toy preview`.*

| Context menu | Interactions |
| --- | --- |
| ![Context menu](docs/context-menu.png) | ![Press, drag, throw, happy](docs/interactions.png) |

*Whirling the stick quickly in your hand leaves a short-lived, wide melted-butter smear behind:*

![Butter smear ribbon while whirling](docs/trail.png)

## Why native Rust instead of Quickshell?

Quickshell would have saved some Wayland protocol plumbing, but this toy needs a tiny
transparent overlay with dynamic **per-shape input regions**, a single-instance toggle
socket, a custom wobbly soft-body simulation and near-zero idle wakeups. A native Rust
client using `smithay-client-toolkit` + `wl_shm` + Cairo gives direct control of all of
those, keeps the release binary around 1 MB and measured idle memory at ~11 MB RSS.
Quickshell would add a Qt/QML runtime with a larger memory footprint and less direct
control over input regions and frame scheduling. The trade-off is roughly 6,000 lines of
our own Wayland/glue/rendering code including tests and comments, kept split into small, testable modules.

It is not a heavy game engine and has **no Electron, browser, webview, GPU or OpenGL
requirement**: rendering is anti-aliased vector graphics into shared-memory buffers, and
audio effects are synthesized as PCM in a few hundred lines using the system
`libpulse-simple` library (served by PipeWire on most Hyprland systems).

## Features

- **One tall 3D butter stick, three built-in designs**
  - `classic` — golden tall block with big glossy eyes, blush and a little `ω` mouth.
  - `minimal` — clean pale block with embossed butter-curl ridges, no face.
  - `melty` — softer tall block that slumps and pools at the bottom, with a content face.
- **Mouse interactions**
  - **Press / poke** anywhere on the butter: the surface really caves in — nearby material
    is pinched toward your thumb, a soft bulge ring forms around it, the top/front faces
    bend inward, and a soft concave shadow + rim light make the dimple read as 3D. Plus
    whole-body squash, springy rebound, squeezed face and a soft squish sound.
  - **Grab and drag**: the stick follows your pointer closely with soft spring lag,
    stretches only modestly (capped around ~17 % elongation, never taffy), and **bows
    locally around the grabbed height** like a soft block being bent. The thumb dent stays
    pressed in while held; face features sink and shift with the surface. **Holding locks
    the orientation to whatever tilt it had when grabbed** — it does not twist or stand
    itself upright in your hand (catch it sideways or upside-down and it stays that way
    while you knead/carry it). Pointer events are mapped against the last committed surface
    frame, so if you move fast and stop while still holding, the stick settles right back
    under your cursor instead of staying offset from it. Drag near an edge and the trailing
    side stays in bounds.
  - **Knead**: hold and move around on the surface; the thumb print, bulge ring, bow and a
    small stretch follow your grip and spring back when released, instead of just moving a
    rigid shape.
  - **Wide melted-butter smear ribbon**: while you hold the stick and whirl/swing it quickly
    (body speed above ~380 px/s), trail samples are stitched into one broad, smooth,
    tapered golden ribbon (roughly 27–48 px thick, tapering to a thin tail) with a crisp
    darker rim and a creamy gloss streak — a continuous smear of melted butter trailing
    from your hand, not separate beads or a blurry haze. Samples live only about
    0.16–0.22 s, the tail thins and fades away, and slow dragging emits nothing. The pool
    is a fixed 24-slot ring buffer (overwrite-oldest), so effects can never grow unbounded,
    and the stick waits for the ribbon to vanish before going to sleep.
  - **Jelly rebound**: pokes, releases, slaps and landings kick all the soft modes together
    — squash, side-to-side shear, bend, bow and the thumb dent — with light damping. A tap
    rings back and forth several visible times (~0.45 s per cycle) before settling in
    about 2 s, so it jiggles like jelly rather than simply snapping back once. Drag
    stretch and bow are deliberately small and hard-capped so it stays soft, not taffy.
  - **Throw / flick**: releasing while moving throws using the pointer velocity and
    direction, and an off-centre flick gives it the normal free spin again (it also spins
    freely while bouncing in the air). Pause before releasing and it just drops gently
    from its held orientation.
  - **Catch it mid-air**: click a flying/bouncing stick and it is caught immediately —
    no drag threshold, its momentum is arrested, and it stays held under your pointer.
    While airborne, fast pointer motion never triggers a hover slap, so swooping in to
    catch it cannot knock it away. Release without moving to drop it gently, or drag/flick
    again to throw it from your hand.
  - **Slap**: a deliberate fast hover swipe across a resting/sliding (grounded) butter
    (no button held) bats it sideways with a surprised face. Slowing down or hovering never
    triggers it, and airborne butter ignores hover swipes so it can always be caught.
  - **Bounce**: gravity, air drag, floor friction and soft floor/wall/ceiling collisions
    with wobble. Energy always decays; after settling, rendering and physics stop.
- **Two display modes**
  - **On-demand**: started by `butter-toy toggle`; rises with an overshoot from the
    bottom-right dock, settles, and exits cleanly (releasing memory and removing its
    socket) when toggled or dismissed.
  - **Persistent**: started with `butter-toy run`; rests as a 34 px-tall peeking sliver at
    the bottom-right edge, wakes when the pointer approaches it or when toggled, and after
    `idle_tuck_secs` of inactivity (12 s by default) tucks itself back to rest. Resting is
    completely event-driven: no frame callbacks, no timers, no polling CPU load.
- **Forgiving touch halo**: pressing, poking, catching, right-clicking and the grab cursor all
  work up to `hit_margin` logical pixels **outside** the visible silhouette, all around it
  (default **40 px ≈ 1 cm** on a 27″ 2560×1440 monitor). You can grab/poke it from just above
  or beside it without having to hit the exact edge. Set `hit_margin = 0` for an exact-shape
  hit area, or tune 0–96 px in the config; clicks beyond the halo pass through as before.
- **Small right-click context menu** on the butter: choose a skin, toggle sound (remembered),
  switch mode (on-demand ↔ persistent), dismiss/tuck away, quit.
- **Sound** (optional, on by default): short, quiet, slightly randomized squish, stretch
  and soft-impact effects. Mute is remembered. No music, loops or continuous sound.
- **Desktop-friendly overlay**: `zwlr_layer_shell_v1` overlay layer, no decorations, no
  keyboard interactivity, focus never stolen. The Wayland input region only covers the
  visible butter (and the open menu's modal area), so everything else clicks through.
- **HiDPI, multi-monitor and hot-unplug aware**: integer buffer scales 1×/2×, active
  monitor chosen at launch (or `--output NAME`), geometry re-clamped on output changes, clean
  exit if the compositor closes the layer surface on monitor removal.

## Requirements

A Hyprland session (tested on Hyprland 0.57.2 / Wayland) and:

| Dependency | Why | Arch package(s) | Debian/Ubuntu equivalent |
| --- | --- | --- | --- |
| Rust ≥ 1.80, Cargo | Build | `rust`, `cargo` | `rustc`, `cargo` |
| Wayland client dev files | Window, layer shell, SHM | `wayland`, `wayland-protocols` (usually present with Hyprland) | `libwayland-dev`, `wayland-protocols` |
| Cairo + FreeType/fontconfig | Vector rendering and menu text | `cairo`, `fontconfig`, `freetype2` | `libcairo2-dev`, `libfontconfig1-dev`, `libfreetype-dev` |
| DejaVu Sans | Menu font (read through fontconfig) | `ttf-dejavu` (usually installed) | `fonts-dejavu-core` |
| PulseAudio simple API | Tiny audio output | `libpulse` (usually present with PipeWire) | `libpulse-dev` |
| `pkg-config`, C linker | Build scripts | `pkgconf`, `gcc` | `pkg-config`, `gcc` |

Runtime audio works through PipeWire's PulseAudio compatibility server. If no audio server
is reachable, effects are silently disabled and everything else keeps working.

No network access, accounts, telemetry or online services are used at runtime.

## Build and test

```sh
cd butter-toy
cargo test                 # 42 automated tests (38 library + 4 CLI/preview)
cargo build --release      # binary: target/release/butter-toy
```

You can render a PNG without a compositor to inspect skins and states:

```sh
./target/release/butter-toy preview --skin classic --state idle --out preview.png
./target/release/butter-toy preview --skin melty --state drag --menu --out menu.png
./target/release/butter-toy preview --skin classic --state whirl --out trail.png
```

## Install

```sh
make install               # installs into ~/.local (binary, icon, desktop entry, docs)
```

`make install` does **not** touch your Hyprland configuration or create a config file. It
installs:

- `~/.local/bin/butter-toy`
- `~/.local/share/applications/butter-toy.desktop` (launcher entry running `butter-toy toggle`)
- `~/.local/share/icons/hicolor/scalable/apps/butter-toy.svg`
- `~/.local/share/doc/butter-toy/` (README, examples, previews)

Use `PREFIX=/usr/local` (with appropriate permissions) or `DESTDIR=...` for packaging.
Make sure `~/.local/bin` is on your `PATH` (or use the full path in keybinds).

The quickest build-and-run without installing is simply
`./target/release/butter-toy toggle` from the repository.

## Hyprland keybinding and configuration

Do **not** replace your config with these snippets — merge only the lines you want. Ready
to copy examples are in [`examples/hyprland.lua`](examples/hyprland.lua) (Hyprland 0.53+
Lua config) and [`examples/hyprland.conf`](examples/hyprland.conf) (legacy `hyprland.conf`).

Lua config (Hyprland 0.57 style, as used on the test machine):

```lua
-- On-demand mode: one key summons / dismisses the butter.
hl.bind("SUPER + B", hl.dsp.exec_cmd("~/.local/bin/butter-toy toggle"))

-- Persistent mode (optional): with `mode = "persistent"` in config.toml,
-- start the resident companion once; it immediately rests in the bottom-right nook.
-- hl.exec_cmd("~/.local/bin/butter-toy run")

-- Optional: no layer open animation for an instant pop-up.
-- hl.layer_rule({
--     name  = "butter-toy-no-anim",
--     match = { namespace = "^butter-toy$" },
--     no_anim = true,
-- })
```

Legacy `hyprland.conf`:

```ini
bind = SUPER, B, exec, ~/.local/bin/butter-toy toggle
# exec-once = ~/.local/bin/butter-toy run      # optional persistent autostart
# layerrule = noanim, butter-toy               # optional
# layerrule = noblur, butter-toy               # optional
```

The layer namespace is `butter-toy`. No example above is applied automatically.

## Choosing a mode

**On-demand (default)** — nothing runs until you press the key. `toggle` starts
`butter-toy` on the currently active monitor; the next `toggle` plays a short tuck animation
and the process exits (~0.6 s), removing its socket and freeing all memory.

```toml
# ~/.config/butter-toy/config.toml
mode = "on-demand"
```

**Persistent** — set `mode = "persistent"` in the config file (or click the **Mode** row
in the menu, or run `butter-toy mode persistent`). Start it with `butter-toy run` at login
(or let the first `butter-toy toggle` launch it awake). It stays resident:

- It rests at the bottom-right edge with only its top ~34 px peeking out and a little
  `z z z`; this resting state uses no CPU.
- Approach the peeking top with the pointer (or send `butter-toy toggle` / `summon`) and
  it springs up into view.
- After `idle_tuck_secs` (default 12) without interaction — pointer off the butter, no
  menu open, simulation settled — it tucks itself back to rest.
- `toggle` (or menu **Tuck away**) sends it back to rest; **Quit** / `butter-toy quit`
  exits the process.

```toml
mode = "persistent"
idle_tuck_secs = 12   # 0 disables automatic tucking
```

The toggle key works in both modes: it wakes a resting persistent butter, tucks an
awake one, and dismisses an on-demand one. If no instance is running, it launches one on
the active monitor.

## Controls while playing

| Input | Result |
| --- | --- |
| **Left click / hold** on the butter (or within its ~40 px halo) | Press in, local dent + squash, jelly rebound on release |
| **Hold + drag** | Knead/stretch the stick; local denting, bulging, bowing and lag make it bend and cave in like soft butter, then throw on release |
| **Release while moving** | Throws with the pointer's recent velocity; stop first for a gentle drop |
| **Fast swipe across the butter** (no click) | Deliberate slap; slower movement and casual hovering do nothing |
| **Right click** on the butter or its halo | Open the context menu (right click again, click elsewhere or leave the surface to close) |
| Menu → **Classic stick / Minimal / Melty stick** | Switch design immediately; saved to config |
| Menu → **Sound** switch | Mute/unmute; saved to config and remembered next launch |
| Menu → **Mode** | Toggle on-demand ↔ persistent; saved to config |
| Menu → **Dismiss / Tuck away** | On-demand: tuck animation then exit. Persistent: tuck to the resting nook |
| Menu → **Quit** | Exit immediately and cleanly |

The pointer shows a grab/grabbing/pointer cursor over interactive parts. The butter never
takes keyboard focus.

## Skins

| Name | Look | Face |
| --- | --- | --- |
| `classic` | Golden tall 3D stick, glossy top, big eyes and blush | Kawaii expressions: content, happy, squeezed, surprised, sleeping |
| `minimal` | Pale creamy tall 3D stick with embossed top ridges, no face | None |
| `melty` | Softer, slumped tall stick with sagging bottom, amber pool and subtle puddle halo | Content/happy/squeezed/surprised/sleeping |

Change skin by right-clicking the butter, with `butter-toy skin <classic|minimal|melty|next|prev>`,
or in `config.toml` (`skin = "melty"`). Changes made in the menu/CLI are remembered.

> Orientation note: the butter is deliberately a **tall, lengthwise (portrait) 3D block**,
> not a horizontal pat. The proportions and rounding live in `src/block.rs::geometry()`.

## Sound and mute

Effects are generated procedurally on demand (no sample files): a soft descending squish,
a short upward stretch glide and a gentle low thump. They are quiet, randomized slightly
in pitch/length, peak well below full scale, never loop, and are dropped if the audio queue
is busy instead of building latency. The audio worker thread is spawned lazily only on the
first audible effect; when muted at launch, no audio library connection is opened at all.

- **Mute/unmute**: menu **Sound** switch, `butter-toy mute` (toggle), `butter-toy mute on|off`,
  `butter-toy unmute`, or `sound = false` in config. The mute setting is remembered: menu
  and CLI changes write `sound = false/true` to the config file.
- **Volume**: `volume = 0.55` (0.0–1.0) in config; `--volume 0.4` for one launch.
- If PipeWire/PulseAudio is unavailable, audio initialization fails quietly; set
  `BUTTER_TOY_LOG_AUDIO=1` to print a diagnostic.

## Configuration

Path: `~/.config/butter-toy/config.toml` (override with `BUTTER_TOY_CONFIG=/path/file.toml`).
Every key is optional; built-in defaults:

```toml
mode = "on-demand"       # "on-demand" or "persistent"
skin = "classic"         # "classic", "minimal" or "melty"
sound = true             # false = muted (remembered)
volume = 0.55            # 0.0 .. 1.0
idle_tuck_secs = 12      # persistent auto-tuck delay; 0 disables
output = ""              # optional wl_output name, "" / "auto" = active monitor
hit_margin = 40          # forgiving touch halo around the butter, logical px (0-96)
```

A full commented copy is in [`examples/config.toml`](examples/config.toml). Unknown keys
are ignored for forward compatibility; invalid values produce a warning on stderr and
fall back to defaults. When the menu or CLI changes a setting, only that key is updated
in place (comments and unrelated lines are preserved) using an atomic write-and-rename.

### CLI and control socket

The first instance owns a Unix socket at `$XDG_RUNTIME_DIR/butter-toy-<wayland-display>.sock`
(override with `BUTTER_TOY_SOCKET`). No extra daemon or listener thread: the socket is
polled by the same event loop.

```text
butter-toy [run] [--mode on-demand|persistent] [--skin classic|minimal|melty]
                  [--muted] [--volume 0.0..1.0] [--idle-tuck SECS]
                  [--output NAME] [--awake]
butter-toy toggle           # toggle; launches on the active monitor if none is running
butter-toy summon | wake    # wake persistent rest / no-op when already visible
butter-toy hide | dismiss   # tuck; on on-demand this plays the exit animation and exits
butter-toy skin <name|next|prev>
butter-toy mute [on|off|toggle]   |  unmute  |  toggle-mute
butter-toy mode <on-demand|persistent>
butter-toy status           # e.g. ok mode=persistent skin=melty sound=on phase=resting pid=...
butter-toy quit
```

Bare `butter-toy` or `butter-toy run` runs directly. `run --output HDMI-A-1` pins the
overlay to a named output (falls back to the active output if missing). Without `--output`,
the layer surface is created with no explicit output so Hyprland places it on the currently
active/focused monitor at launch.

### Shell completions

From the repository root, choose the setup for your shell. Completions work
without a running toy or Wayland session.

- **Bash** — run `source contrib/completions/butter-toy.bash` (use an absolute path in `~/.bashrc`).
- **Zsh** — add `fpath=(/absolute/path/to/butter-toy/contrib/completions $fpath)` to `~/.zshrc` before `autoload -Uz compinit && compinit`.
- **Fish** — copy `contrib/completions/butter-toy.fish` into `~/.config/fish/completions/` and start a new shell.

## Performance and resource usage

Design choices that keep it light:

- Single-threaded main loop with `poll(2)` over the Wayland socket + IPC listener; no
  polling loops, no per-frame thread wakeups besides Wayland frame callbacks while a
  spring is actually moving.
- One lazily-created audio worker thread; when muted/no sound has played, there is just
  one thread.
- `wl_shm` software rendering into a fixed 720×720 logical (1440×1440 at 2×) slot pool,
  viewport damage = full buffer only when a frame is drawn. No GPU/EGL/OpenGL/Vulkan.
- Physics runs in fixed 1/240 s substeps only when animating; after springs drop below
  tight thresholds for 0.12 s, every mode is snapped to exact zero and `sleeping = true`.
  Rendering stops immediately when settled; input or the idle-tuck deadline is the only
  thing that wakes the loop.
- Dynamic input region from the deformed silhouette plus its forgiving halo (11 horizontal
  strips) and the menu when open; transparent padding beyond that passes clicks straight through.
- No per-frame Rust heap allocations in the simulation/render loop (fixed arrays for
  contour, polygons, input rects and sound events; menu layout is a stack array).

### Measured results (final build)

Environment: Arch Linux, Hyprland 0.57.2 (Wayland), Intel Core i5-12400F, 15 GiB RAM,
monitor 2560×1440@100 Hz scale 1, `cargo build --release`, 720×720 layer, Classic stick,
no compositor animations on the layer, measured from `/proc/<pid>/status`,
`smaps_rollup` and `/proc/<pid>/stat` (Linux `USER_HZ = 100`).

| Scenario | VmRSS | PSS | Threads | CPU |
| --- | ---: | ---: | ---: | --- |
| On-demand, settled after rising, sound on, no menu opened yet | **11.4 MB** (11,416 kB) | 4.2 MB | 3 (`butter-toy`, `butter-audio`, PulseAudio client helper) | **0 ticks over 5 s = 0.0 %** |
| Persistent, cold rest in the bottom-right nook, muted | **10.7 MB** (10,704 kB) | 3.75 MB | 1 | **0 ticks over 5 s = 0.0 %** |
| Summon/rise animation on the 1× monitor, until settled | 10.7 MB | 3.8 MB | 1 | 26 ticks over 2.2 s ≈ **0.26 s CPU (~12 % of one core while animating)** |
| Cold rest + rise on a 2× HiDPI virtual output (1440×1440 buffers) | 16.7 MB idle / 16.7 MB after rise | 6.1 MB | 1 | 0 ticks over 5 s at rest; 44 ticks over 2.4 s during rise ≈ **18 % of one core** |
| After opening the menu (fontconfig/Cairo text caches loaded) and playing | up to **~24.5 MB** observed (24,488 kB) | up to ~12.2 MB | 3 | idle again at 0 ticks/s once settled |
| Hard hover swipe + throw, ~4.85 s of bounce/wobble until sleep (measured during testing, before the final kneading upgrade; same renderer path, so approximate) | ~19 MB warm | ~6.7 MB | 3 | 86 ticks over 4.85 s ≈ **18 % of one core while active** |

Notes:

- The ~8 MB difference after opening the menu is one-time font/fontconfig/FreeType cache
  and Cairo heap allocation for menu text; it stays mapped after the menu closes. The
  sunset-and-rise vector `z z z` deliberately avoids loading fonts while resting.
- RSS includes shared libraries and the `wl_shm` memfd pool; PSS (proportional set size)
  is the fairer private-ish figure. Both are well under the 40 MB target.
- GPU usage is zero (pure CPU rasterization into SHM). There are no background threads
  other than the lazily started short-lived audio worker; no timers exist in rest.
- At 2× output scale the wl_shm pool holds larger 1440×1440 buffers, so resting RSS
  rises to ~16.7 MB; it still stays far below 40 MB.
- Measurements vary with compositor state and which interaction was last used; the
  numbers above are real samples, not estimates.

## Testing

### Automated tests (`cargo test`)

42 tests pass (38 library tests + 4 CLI/preview tests):

- **Physics/state transitions (`src/physics.rs`)** — 24 tests:
  - on-demand rise overshoots playfully, settles exactly, then no state changes across
    time; persistent rest stays idle and wakes/tucks with no jitter;
  - dismissing tucks out below the screen and requests exit;
  - poke dents/squashes inward, rebounds, emits a squish sound and returns to rest;
    presses outside are ignored;
  - the forgiving halo: a point outside the silhouette but within `hit_margin` registers a
    press, while a point beyond the margin is rejected, and margin 0 restores exact-shape hits;
  - fast whirling while held emits a continuous ribbon of smear samples, the pool stays
    ≤ 24, slow dragging emits zero samples, and the whole smear fades before sleep;
  - centre press pinches the interior toward the thumb, bulges the rim outward, keeps a
    deep local dent while drag-kneading, bows the stick around the grip, and releases to
    exact zero;
  - a tap release rings in squash, shear, bend and bow with repeated sign reversals in
    every mode (7–8 zero crossings in a 2 s tap test) and settles completely;
  - a long hard drag stays bounded: principal elongation ≤ 0.18 (asserted ≤ 0.19) and
    bow ≤ 22 px;
  - drag stretching/lag/tilt, throw velocity from pointer, clean settling inside bounds;
    pausing before release does not throw with stale velocity;
  - catching a flying/spinning stick mid-air engages the grab immediately, arrests its
    momentum, holds it in the hand without drifting or falling, can be carried and thrown
    again, and a gentle catch released without moving drops straight down;
  - holding a tilted or spinning stick keeps its exact grabbed orientation for the whole
    drag (no auto-uprighting or torque twist), while releasing with an off-centre flick
    restores the normal free spin;
  - a fast hover swoop across an airborne stick never slaps it, so it can be caught;
  - fast hover swipe slaps once, slow hover never does;
  - throws bounce off left and right screen edges without escaping and settle;
  - floor bounces decay for all skins with exact zero final energy;
  - screen resize keeps the stick on-screen and relocates a settled dock companion;
  - and a randomized 14-round grab/drag/release "abuse" test per skin always settles
    inside the screen;
  - expression transitions (Surprised/Squeezed/Happy/Content/Sleeping);
  - pressing during rising finishes the entrance; tucking during rising works.
- **Geometry & input strips (`src/block.rs`)** — 3 tests: tall 3D proportions/depth/centering,
  closed evenly-sampled silhouette contour within bounds, and halo input-region strips that
  cover points 24 px outside the silhouette while rejecting points 62 px away.
- **Config** — 4 tests: parsing, clamping/defaults on invalid input, atomic in-place
  updates preserving comments, missing file defaults.
- **IPC** — 3 tests: command parsing, socket roundtrip + cleanup, second-instance refusal
  and stale-socket recovery.
- **Menu** — 2 tests: layout fits and rows don't overlap; hit-testing.
- **Audio synthesis** — 2 tests: short duration, quiet bounded peaks, click-free fades,
  variation between plays.
- **CLI / preview (`tests/cli.rs`)** — 4 tests: help/version, clean failure on unknown
  command, "not running" status error, PNG previews for every skin and several states
  (PNG signature + 720×720 dimensions).

### Manual testing on Hyprland (performed on the test machine)

- `hyprctl layers` shows a single `butter-toy` layer at overlay level; geometry follows
  the stick while dragging and settles at the dock/sliver positions.
- **Click-through**: a temporary fullscreen GTK4 click receiver underneath the layer
  logged clicks at transparent points inside the toy's 720×720 layer bounds, while a click
  on the butter was swallowed by the toy (no log entry) and poked it instead.
- **Focus**: `hyprctl activewindow` stayed on the window underneath during pokes, drags and
  menu use; layer uses `KeyboardInteractivity::None` and creates no keyboard object.
- **Drag / throw / edge collisions**: dragged to the top-left corner (layer margins became
  negative, e.g. origin `-243,-270`, confirming partial off-screen placement works),
  released, bounced off walls/floor, settled upright and returned to zero CPU; a fast
  hover swipe batted it into the right edge where it bounced and settled.
- **Menu**: right-click on the butter opens the menu, which flips to the left near the
  right screen edge; switching skins, sound, mode, tucking and quitting all work and
  persist. (A live session also independently exercised Minimal/Melty selection while the
  test instance was running.)
- **On-demand toggle**: fresh `toggle` launches and rises on the active monitor; next
  `toggle` returns `phase=tucking`, exits in ~0.62 s, removes the socket, no process left.
- **Persistent flow**: `run` with `mode = "persistent"` starts resting at the bottom-right
  sliver; approaching the sliver wakes it; leaving it alone auto-tucks after 12 s; `toggle`,
  `summon`, `hide`, `skin next`, `mute toggle`, `mode on-demand` were all exercised over IPC.
- **HiDPI / second output**: a virtual headless output (1920×1080 at scale 2, logical
  960×540) was made active; a fresh `toggle` placed the layer there and rendered crisp
  double-resolution buffers (the first test caught a CTM-reset bug that shrank the content
  by half on 2× outputs; fixed and re-verified). Removing that output while the toy was
  attached made the toy exit cleanly and remove its socket.
- **Audio**: `pactl list sink-inputs` showed a `butter-toy` / "Butter toy effects" stream
  once an effect played; synthesis tests bound peak level and confirm variation.
- **Signals / clean exit**: `quit` and dismissal remove the socket and end the process;
  SIGINT/SIGTERM/SIGHUP set a flag consumed by the poll loop for clean shutdown.

## Limitations and honest notes

- One layer surface is bound to the monitor that was active at launch. It does not migrate
  itself to another monitor if you later focus a different one; unplugging/removing its
  output closes the layer and exits cleanly (run `toggle` again to respawn). Use
  `--output NAME` to pin a monitor, or start a new instance via toggle on the desired one.
- Live output mode changes trigger `configure`/`update_output` and re-clamp geometry
  (covered by unit tests); on the test session I could not change an existing output's
  mode via `hyprctl keyword monitor` because the active config uses Hyprland's Lua format,
  so that exact live path wasn't exercised end-to-end. HiDPI 2× and hot-unplug were.
- The input region is built from 11 integer rectangles approximating the deformed
  silhouette **expanded by `hit_margin`** (default 40 px ≈ 1 cm; plus the menu's modal union
  rectangle while open). This halo is deliberate so touching near the butter grabs it, which
  means clicks within ~1 cm around the butter are captured by the toy; everything farther
  out passes straight through. Inside the halo the physics test uses the exact Euclidean
  distance to the deformed outline, so extreme corners behave consistently.
- While the context menu is open, its modal union with the butter (the rectangular hull
  around both) captures clicks so transparent space between them does not fall through;
  clicking that padding closes the menu. With the menu closed, click-through is exact to
  the shape strips.
- Hover-swipe slap needs a clearly fast motion (≥ ~1550 px/s sustained over ~32 px inside
  the butter); this threshold is tuned so simply rushing to click the butter doesn't count
  as a slap.
- Audio quality is intentionally modest, quiet and lo-fi (synthesized sine/noise
  envelopes) and relies on the PulseAudio-compatible server; if that is missing, the toy
  is silent.
- The menu font is DejaVu Sans via fontconfig; if it is missing, fontconfig falls back to
  another sans font, which may slightly change text metrics.
- The code is Linux/Wayland-specific (uses `/proc` only for measurement, not runtime;
  `poll`, Unix sockets, `libpulse-simple`). The 3D butter is an oblique vector projection
  with spring-mode deformation rather than a full mesh/soft-body solver — that is what
  keeps it tiny and fast while still looking and feeling soft.

## Contributing

Issues and pull requests are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md) and the
[issue templates](https://github.com/Ammar20102346/butter-toy/issues/new/choose). Good
starter areas: extra lightweight skins, packaging (AUR/Nix/distro), testing on other
wlroots compositors, and documentation/preview polish. If Butter Toy makes you smile,
starring the repo or sharing a short clip in
[Show and tell](https://github.com/Ammar20102346/butter-toy/discussions/4) genuinely helps
other desktop tinkerers find it — no fake numbers or hype needed.

## Removal

```sh
make uninstall             # removes installed binary, desktop entry, icon and docs
rm -rf ~/.config/butter-toy  # optional: remove remembered settings (skin/mute/mode)
```

If you added the example `hl.bind` / `exec-once` lines to your Hyprland config, remove
those lines and reload Hyprland. Nothing else was modified by installation. If the toy is
running, `butter-toy quit` (or the menu's **Quit**) stops it; toggling it off in on-demand
mode exits automatically.

## Project layout

```text
butter-toy/
├── Cargo.toml / Cargo.lock      small dependency set (SCTK, cairo-rs, wayland-client, libc)
├── Makefile                     build / test / install / uninstall / preview / run
├── src/
│   ├── main.rs                  CLI, launch/toggle logic, preview command
│   ├── app.rs                   Wayland layer shell, poll loop, input regions, IPC hooks
│   ├── block.rs                 tall 3D cuboid geometry + contour sampling
│   ├── physics.rs               soft-body spring modes, collisions, state machine, tests
│   ├── render.rs                Cairo vector rendering: 3D faces, face expressions, menu
│   ├── menu.rs                  menu layout / hit testing
│   ├── audio.rs                 procedural PCM synthesis + tiny libpulse-simple FFI worker
│   ├── config.rs                tiny TOML-subset config load/atomic update, tests
│   ├── ipc.rs                   Unix socket control protocol, tests
│   └── preview.rs               offline PNG preview renderer
├── tests/cli.rs                 CLI / preview integration tests
├── examples/                    config.toml, hyprland.lua, hyprland.conf snippets
├── assets/                      SVG icon and .desktop entry
└── docs/                        preview images used in this README
```

## License

MIT
