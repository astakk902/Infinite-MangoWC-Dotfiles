<div align="center">
  <img src="assets/mango.svg" alt="Mango Logo" width="120"/>

  <h1>Mango Wayland Compositor</h1>

  <p>A fast, feature-rich Wayland compositor.</p>

<a href="https://github.com/mangowm/mango/stargazers"><img src="https://img.shields.io/github/stars/mangowm/mango?style=flat&color=orange" alt="Stars"/></a>
<a href="https://github.com/mangowm/mango/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue?style=flat" alt="License"/></a>
<a href="https://repology.org/project/mangowm/versions"><img src="https://repology.org/badge/tiny-repos/mangowm.svg" alt="Packaged in"/></a>
<a href="https://discord.gg/CPjbDxesh5"><img src="https://img.shields.io/discord/1430889676264177687?style=flat&logo=discord&label=discord" alt="Discord"/></a>

</div>

---

> ### This fork: Mango Infinite Canvas
>
> Adds a per-tag **infinite canvas** camera on top of Mango: pan the workspace
> with the mouse, zoom in and out around the viewport center, and keep a
> separate camera per tag. Everything else stays stock Mango.
>
> - Feature guide: [docs/infinite-canvas.md](docs/infinite-canvas.md)
> - Build without Nix: `./build.sh --prefix /usr`
> - Build with Nix: `nix build .#default`

---

## Dotfiles

This repository also holds the complete rice: the compositor, the Rust panels,
the launcher, the Waybar/Matugen/Foot configs, the Mango scripts and the
wallpaper collection. `dots/` mirrors `$HOME`.

### Components

| Component | Path | What it is |
| --- | --- | --- |
| Compositor | `src/`, `include/` | This Mango fork: infinite canvas, wheel layout, focus cycle, canvas-bound wallpaper |
| Panels | `rust-panels/` | `wallpaper-picker` (`SUPER + W`) and `control-panel` (daemon, toggled from Waybar) in Rust (wl_shm + tiny-skia) |
| Launcher | `mlauncher/` | App launcher in Rust, opened by the Waybar launcher button |
| ASCII eye | `ascii-eye/` | Optional bottom-layer ASCII eye that follows the cursor (disabled in `config.conf` by default) |
| Configs | `dots/` | Mango, Waybar, Matugen templates, Foot, panel palettes and legacy Quickshell panels |
| Wallpapers | `wallpapers/` | 33 wallpapers, including a 4K live wallpaper video |

### Where each file goes

| Repo path | Install to |
| --- | --- |
| `dots/mango/` | `~/.config/mango/` |
| `dots/waybar/` | `~/.config/waybar/` |
| `dots/matugen/` | `~/.config/matugen/` |
| `dots/foot/` | `~/.config/foot/` |
| `dots/rust-panels/` | `~/.config/rust-panels/` |
| `dots/ascii-eye/` | `~/.config/ascii-eye/` |
| `dots/quickshell/` | `~/.config/quickshell/` (legacy panels, not started by the current config) |
| `dots/local/bin/wallpaper` | `~/.local/bin/wallpaper` (executable) |
| `wallpapers/` | `~/Imagens/wallpapers/` |

### Build

The compositor, without Nix:

```sh
./build.sh                      # builds into ./build
install -Dm755 build/mango ~/.local/bin/mango
```

The Rust components (Rust edition 2024):

```sh
for p in rust-panels mlauncher ascii-eye; do
    (cd "$p" && cargo build --release)
done
install -Dm755 rust-panels/target/release/wallpaper-picker \
               rust-panels/target/release/control-panel \
               mlauncher/target/release/mlauncher \
               ascii-eye/target/release/ascii-eye ~/.local/bin/
```

### Restoring on another machine

```sh
git clone https://github.com/astakk902/Infinite-MangoWC-Dotfiles.git ~/Projects/mango-infinite
cd ~/Projects/mango-infinite

# compositor + Rust panels
./build.sh
for p in rust-panels mlauncher ascii-eye; do (cd "$p" && cargo build --release); done
mkdir -p ~/.config ~/.local/bin ~/Imagens
install -Dm755 build/mango \
               rust-panels/target/release/wallpaper-picker \
               rust-panels/target/release/control-panel \
               mlauncher/target/release/mlauncher \
               ascii-eye/target/release/ascii-eye ~/.local/bin/

# dotfiles and wallpapers
cp -r dots/mango dots/waybar dots/matugen dots/foot dots/rust-panels dots/ascii-eye ~/.config/
# optional legacy Quickshell panels: cp -r dots/quickshell ~/.config/
install -Dm755 dots/local/bin/wallpaper ~/.local/bin/wallpaper
chmod +x ~/.config/mango/scripts/*.sh
cp -r wallpapers ~/Imagens/

# apply the first wallpaper (also regenerates the Matugen palette and panel colors)
~/.config/mango/scripts/wallpaper.sh ~/Imagens/wallpapers/winter1.png
```

When Mango starts, the `exec_once` lines in `dots/mango/config.conf` launch
`wallpaper.sh --restore`, `audio.sh`, `control-panel` and Waybar. `SUPER + W`
opens the wallpaper picker, `SUPER + D` opens rofi, `SUPER + V` toggles the
wheel layout on the canvas and `CTRL + M` toggles canvas mode (see
[docs/infinite-canvas.md](docs/infinite-canvas.md) for all canvas bindings).
Changing wallpapers (picker or `wallpaper.sh <path>`) cross-fades over 0.8 s
with `awww`; the Matugen palette is regenerated in the background so the
picker closes right away. Startup (`--restore`) applies without a transition.

> Some configs contain absolute paths under `/home/qprisma` (e.g.
> `dots/mango/config.conf`, the Waybar `control-panel` command and the Matugen
> Zen profile path); adjust them to your user after cloning. The Rust panels
> resolve their wallpaper, state and color paths from `$HOME` at runtime.

### Runtime dependencies

Besides Mango itself (built from this repo, see [Installation](#installation)):

- **Wayland basics:** `waybar`, `foot`, `rofi`, `matugen`, `awww`, `grim`, `slurp`, `wl-clipboard`, `playerctl`, `ffmpeg` (video wallpapers/thumbnails), `mpvpaper` (optional, real animated video wallpaper)
- **Hardware/status:** `brightnessctl`, `wpctl` (WirePlumber), `nmcli` (NetworkManager), `bluetoothctl` (BlueZ), `xprop` (XWayland session bus export)
- **Legacy Quickshell panels (optional):** `quickshell`

---

https://github.com/user-attachments/assets/bb83004a-0563-4b48-ad89-6461a9b78b1f

https://github.com/user-attachments/assets/0e480a7d-b0c3-459c-97d2-96aabd58667c



> See all layouts in action at [mangowm.github.io](https://mangowm.github.io/)

## Why Mango?

- **Lightweight & fast** — no functionality compromised
- **Excellent xwayland support** — run X11 apps without friction(Supports scale without blurring)
- **Tags, not workspaces** — each tag maintains its own independent window layout
- **Smooth animations** — window open/move/close, tag transitions, layer surfaces
- **Flexible layouts** — scroller, vertical-scroller, master-stack, monocle, dwindle and more
- **Rich window states** — swallow, group, minimize, maximize, global, overlay, fakefullscreen
- **Window effects** — blur, shadow, corner radius, opacity (via scenefx)
- **Excellent input method support** — text-input v2/v3
- **Powerful scratchpad** — sway-style scratchpad, special workspace and named-scratchpad support
- **label jump overview** — see all windows at a glance with easymotion jump label.
- **draggable workspace overview** — inspect only non-empty tags and drag windows between them.
- **Gnome-style application switcher** — quick switching between apps
- **IPC** — send/receive messages from external programs
- **Hot-reload config** — no restart needed for keybinding changes
- **Zero flickering** — every frame is correct

## Vision

**Stability first.** After months of testing, Mango is solid enough for daily use. Breaking changes will be minimal.

**Practicality over novelty.** Features get added when they genuinely improve daily workflows — not for the sake of completeness.

**Focused scope.** Niche requests are evaluated by community interest. Significant upvotes move things forward.

## AI Policy

- **Pull requests:** AI may be used to assist in preparing a pull request (PR), but direct AI-generated PRs are not accepted. Contributors must clearly understand what the code does, whether the implementation is reasonable and rigorous, whether it wastes resources, and whether the implementation is sufficiently convergent rather than scattered.

- **Bug reports:** Using AI to report bugs is acceptable. AI-provided information may serve as reference material, which is preferable to reports that provide no reference information.

## Installation

[![Packaging status](https://repology.org/badge/vertical-allrepos/mangowm.svg)](https://repology.org/project/mangowm/versions)

### Arch Linux

```bash
yay -S mangowm-git
```
#### use my config
- install dependencies
```
yay -S rofi foot xdg-desktop-portal-wlr swaybg waybar wl-clip-persist cliphist wl-clipboard wlsunset xfce-polkit swaync pamixer wlr-dpms sway-audio-idle-inhibit-git swayidle dimland-git brightnessctl swayosd wlr-randr grim slurp satty swaylock-effects-git wlogout sox
```
- clone config
```
git clone https://github.com/DreamMaoMao/mango-config.git ~/.config/mango
```

### Other distributions

See the [Installation Guide](https://mangowm.github.io/docs/wm/installation) for Fedora, Gentoo, Guix, NixOS, openSUSE, PikaOS, AerynOS, and building from source.

## Infinite Canvas - step by step (any distro)

The canvas is plain C on top of wlroots/scenefx: nothing in it is Nix-specific.
The only work is getting the dependencies and starting the session.

### 1. Install the build dependencies

You need Meson, Ninja, pkg-config and the development packages for Wayland,
libinput, libdrm, libxkbcommon, pixman, pcre2, cjson, Pango, Cairo, OpenGL ES
and (optionally, for X11 apps) Xwayland and libxcb.

```bash
# Arch
sudo pacman -S base-devel meson ninja pkgconf wayland wayland-protocols \
  libinput libdrm libxkbcommon pixman pcre2 cjson pango cairo mesa \
  xorg-xwayland libxcb

# Fedora
sudo dnf install gcc meson ninja-build pkgconf-pkg-config wayland-devel \
  wayland-protocols-devel libinput-devel libdrm-devel libxkbcommon-devel \
  pixman-devel pcre2-devel cjson-devel pango-devel cairo-devel mesa-libGLES \
  xorg-x11-server-Xwayland libxcb-devel

# Debian / Ubuntu
sudo apt install build-essential meson ninja-build pkg-config libwayland-dev \
  wayland-protocols libinput-dev libdrm-dev libxkbcommon-dev libpixman-1-dev \
  libpcre2-dev libcjson-dev libpango1.0-dev libcairo2-dev libgles-dev \
  xwayland libxcb1-dev

# Void
sudo xbps-install -S base-devel meson ninja pkgconf wayland-devel \
  wayland-protocols libinput-devel libdrm-devel libxkbcommon-devel \
  pixman-devel pcre2-devel cJSON-devel pango-devel cairo-devel \
  libglvnd-devel glu-devel xorg-server-xwayland libxcb-devel \
  xcb-util-wm-devel seatd hwdata libdisplay-info-devel libliftoff-devel
```

> Void already packages `wlroots-devel` 0.20 and `scenefx-devel` 0.5, so on
> that distro step 2 becomes:
> `sudo xbps-install -S wlroots-devel scenefx-devel`.

### 2. Build wlroots 0.20 and scenefx 0.5

Most distributions do not package these exact versions yet:

```bash
git clone -b 0.20.2 https://gitlab.freedesktop.org/wlroots/wlroots.git
cd wlroots && meson setup build -Dprefix=/usr && sudo ninja -C build install
cd ..

git clone -b 0.5 https://github.com/wlrfx/scenefx.git
cd scenefx && meson setup build -Dprefix=/usr && sudo ninja -C build install
cd ..
```

> On NixOS (or any machine with Nix) you can skip all of this:
> `nix build .#default` produces `./result/bin/mango` with everything pinned.

### 3. Build and install Mango

```bash
git clone https://github.com/astakk902/Infinite-MangoWC-Dotfiles.git mango-infinite
cd mango-infinite
./build.sh --prefix /usr          # checks dependencies, builds
sudo ./build.sh --prefix /usr --install
```

`build.sh` is a thin wrapper around Meson; if you prefer:

```bash
meson setup build -Dprefix=/usr
ninja -C build
sudo ninja -C build install
```

### 4. Configure the canvas

```bash
mkdir -p ~/.config/mango
cp /etc/mango/config.conf ~/.config/mango/config.conf   # or config.toml
```

Add (or uncomment) in `~/.config/mango/config.conf`:

```ini
# drag the empty canvas with the left mouse button
canvas_mouse_pan=1
# new windows spawn free at the viewport instead of the tiling box
canvas_free_windows=1
# CTRL + scroll wheel zooms under the pointer
canvas_scroll_zoom=1
canvas_zoom_step=1.1
canvas_zoom_min=0.25
canvas_zoom_max=4.0
canvas_pan_step=120

# zoom / pan / reset
bind=CTRL+SUPER,Up,canvaszoomin
bind=CTRL+SUPER,Down,canvaszoomout
bind=CTRL+SUPER,0,canvaszoomreset
bind=CTRL+SUPER+SHIFT,0,canvasreset
bind=CTRL+SUPER,h,canvaspan,left
bind=CTRL+SUPER,l,canvaspan,right
bind=CTRL+SUPER,k,canvaspan,up
bind=CTRL+SUPER,j,canvaspan,down
bind=CTRL+SUPER,c,canvascenterclient
bind=CTRL+SUPER,f,togglefloating,
```

There is a ready-made fragment in [`dots/mango/canvas.conf`](dots/mango/canvas.conf);
include it with `source=~/.config/mango/canvas.conf`.

### 5. Input permissions and session start

- On systemd distributions, logind grants input access automatically; make sure
  your user is in the `video` and `input` groups.
- On non-systemd distributions use `seatd` and add your user to the `video`
  group (`seatd -g video` or the distro service).
- Start from a TTY with `mango`, or from a display manager: the
  `mango.desktop` session file is installed into
  `$prefix/share/wayland-sessions`.

### 6. Using it

- Left-drag on empty space: pan the canvas.
- `CTRL + scroll`: zoom under the pointer (`SUPER + scroll` keeps switching
  workspaces).
- `CTRL+SUPER+Up/Down`: zoom, `CTRL+SUPER+0`: reset zoom,
  `CTRL+SUPER+Shift+0`: reset zoom and pan.
- New windows open free on the canvas; `togglefloating` puts a window back in
  the tiling layout (its canvas position is preserved).
- Each tag remembers its own camera.

## Documentation

- **[mangowm.github.io](https://mangowm.github.io/)** — website docs with configuration reference, keybindings, layouts, IPC, and more
- **[GitHub Wiki](https://github.com/mangowm/mango/wiki/)** — community-maintained wiki

## Community

Join us on **[Discord](https://discord.gg/CPjbDxesh5)**

## Acknowledgements

- [wlroots](https://gitlab.freedesktop.org/wlroots/wlroots) — Wayland protocol implementation
- [dwl](https://codeberg.org/dwl/dwl) — the foundation Mango builds on
- [scenefx](https://github.com/wlrfx/scenefx) — window effects library
- [owl](https://github.com/dqrk0jeste/owl) — animation groundwork
- [sway](https://github.com/swaywm/sway) — protocol reference

## Sponsor

If Mango makes your desktop better, consider supporting its development.

Thanks to everyone who has sponsored this project:

<table>
  <tr>
    <!-- add new sponsors here: copy the <td>...</td> block below -->
    <td align="center">
      <a href="https://github.com/dl09r">
        <img src="https://unavatar.io/github/dl09r" width="48" style="border-radius:50%"/><br/>
        <sub>dl09r</sub>
      </a>
    </td>
    <td align="center">
      <a href="https://github.com/tonybanters">
        <img src="https://unavatar.io/github/tonybanters" width="48" style="border-radius:50%"/><br/>
        <sub>tonybanters</sub>
      </a>
    </td>
    <td align="center">
      <a href="https://github.com/vinthara">
        <img src="https://unavatar.io/github/vinthara" width="48" style="border-radius:50%"/><br/>
        <sub>vinthara</sub>
      </a>
    </td>
    <td align="center">
      <a href="https://github.com/stepbrobd">
        <img src="https://unavatar.io/github/stepbrobd" width="48" style="border-radius:50%"/><br/>
        <sub>stepbrobd</sub>
      </a>
    </td>
  </tr>
</table>

Crypto donations accepted:

<table>
  <tr>
    <td valign="middle">
      <strong>Network:</strong> BEP20 (BSC)<br/>
      <strong>Address:</strong> <code>0xf9cda472f2556671d2504afc4c35340ec5615da1</code>
    </td>
    <td valign="middle">
      <img width="120" alt="sponsor QR" src="assets/crypto_sponserme_qrcode.png" />
    </td>
  </tr>
</table>
