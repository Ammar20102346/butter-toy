# Contributing to Butter Toy

Thanks for wanting to make the butter squishier! Issues and pull requests are welcome.

## Quick start

```sh
git clone https://github.com/Ammar20102346/butter-toy.git
cd butter-toy
cargo test
cargo run --release -- toggle        # or: make install && ~/.local/bin/butter-toy toggle
```

Native build dependencies are listed in the [README](README.md#requirements): Rust, the
Wayland client library, Cairo, and the PulseAudio simple API (`libpulse`). On Arch:

```sh
sudo pacman -S --needed rust cargo wayland wayland-protocols cairo fontconfig \
  freetype2 ttf-dejavu libpulse pkgconf gcc make
```

## Before opening a PR

- Run `cargo test` and `cargo clippy --all-targets -- -D warnings`; CI runs both on Ubuntu.
- Keep the hot path allocation-free and event-driven: no polling loops, no new threads
  unless unavoidable and justified, and the toy must stop rendering and settle to exact
  zero when idle.
- See the physics in `src/physics.rs` (fixed arrays, 1/240 s substeps) and rendering in
  `src/render.rs` (Cairo into a `wl_shm` buffer). Add or adjust a unit test when changing
  spring constants, state transitions, hit margins or input-region strips.
- UI or behaviour changes should update the README (and `docs/` previews if relevant).
- Do not claim capabilities that are not implemented or measured. The project deliberately
  documents real measurements and limitations.

## Good places to help

- More skins or subtle expressions (keep them lightweight and vector-drawn).
- Packaging: AUR `PKGBUILD`, Nix flake, distro packages.
- Testing on other wlroots compositors (Sway, river, etc. — only layer-shell + wl_shm are
  required; Hyprland is the primary target and what the IPC/CLI workflow is tested on).
- Accessibility ideas that preserve click-through and near-zero idle cost.
- Documentation fixes, extra preview states, or smaller/smoother demo captures.

## Reporting bugs

Please include:

- Hyprland version (`hyprctl version`), monitor layout/scale, and whether you use `--output`.
- Mode (`on-demand` / `persistent`), skin, and config file if any.
- Steps to reproduce, expected vs actual behaviour, and whether animations were settled
  when it happened.
- Output of `butter-toy status` if an instance is running.

Please avoid attaching long recordings of copyrighted wallpaper/browser content; cropped
screenshots or `butter-toy preview` PNGs are enough.

## Generated demo assets

`docs/demo.gif` and `docs/demo.mp4` are rendered from the real simulation by
`examples/render_demo.rs`:

```sh
cargo run --release --example render_demo -- /tmp/butter-demo-frames
ffmpeg -y -framerate 24 -i /tmp/butter-demo-frames/frame_%04d.png \
  -vf "scale=480:480:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=144:stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" \
  -loop 0 docs/demo.gif
```
