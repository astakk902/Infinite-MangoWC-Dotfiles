---
title: Infinite Canvas
description: Pan and zoom the workspace like an infinite desktop with the Mango Infinite Canvas fork.
---

Infinite Canvas turns every tag into an unbounded 2D workspace with its own
camera. Windows keep their absolute position on the canvas while the viewport
pans and zooms over them, similar to the Hyprland infinite-canvas plugins.

## How it works

Each tag of each monitor owns a camera:

- **pan** (`canvas_x`, `canvas_y`) - the canvas point shown at the center of
  the viewport,
- **zoom** (`canvas_zoom`) - magnification around the viewport center.

Tiled and floating windows are parented to dedicated canvas scene trees
(`Monitor.canvas_layers`). The background layer (wallpaper) follows the camera
too: its single layer surface is reparented to the canvas background tree, so
panning and zooming move and scale the wallpaper together with the windows,
without repeating or tiling copies. It never shrinks inside the viewport: when
zooming out it stays at covering size, and its pan is clamped so its edges
cannot enter the screen. Everything else - bars, notifications, fullscreen
windows and overlay layer surfaces - stays anchored to the output. Before every output frame the compositor
re-applies the camera to those trees: node positions are scaled around the
viewport center, buffer destination sizes, borders, shadows, blur regions and
corner radii are scaled to match, and pointer input is mapped back to canvas
coordinates.

The camera state is stored per tag, so switching tags switches canvas, and
switching back restores the exact camera you left.

## Free windows

By default (`canvas_free_windows=1`) a window that opens on a canvas tag is
placed floating at the center of the current viewport (with a small cascade for
consecutive windows). The tiling layout no longer pulls it back into the fixed
layout box, so the tag really behaves like an infinite desktop: drag windows
anywhere, pan away, open another one where you are.

Set `canvas_free_windows=0` to keep the classic tiling behavior.

## Default keybindings

| Binding | Action |
| --- | --- |
| `CTRL+SUPER+Up` | zoom in (`canvaszoomin`) |
| `CTRL+SUPER+Down` | zoom out (`canvaszoomout`) |
| `CTRL+SUPER+0` | reset zoom (`canvaszoomreset`) |
| `CTRL+SUPER+SHIFT+0` | reset zoom and pan (`canvasreset`) |
| `CTRL+SUPER+h/j/k/l` | pan the camera (`canvaspan,left/down/up/right`) |
| `CTRL+SUPER+c` | center the focused window (`canvascenterclient`) |
| `CTRL + scroll` | zoom in/out under the pointer (`canvas_scroll_zoom`) |
| `CTRL + m` | toggle infinite canvas mode (`togglecanvas`) |
| `SUPER + v` | toggle the wheel layout (`canvaswheel`) |
| `CTRL + s` | release the focused window from the wheel (`canvaswheelrelease`) |
| `CTRL + f` | cycle focus between windows, centering the camera (`focuscycle`) |
| `Left-drag` on empty space | pan with the mouse |
| `Left-drag` on a window | move it; releasing while moving glides (ice-cube inertia) |

All actions can be rebound, including to `axisbind` for scroll wheels, e.g.:

```ini
axisbind=CTRL+SUPER,UP,canvaszoomin
axisbind=CTRL+SUPER,DOWN,canvaszoomout
```

## Configuration

```ini
# allow dragging the empty canvas with the left mouse button
canvas_mouse_pan=1
# new windows spawn free at the viewport instead of joining the layout
canvas_free_windows=1
# CTRL + scroll wheel zooms the tag under the pointer
canvas_scroll_zoom=1
# nearest-neighbor filter when zoomed in: crisper at integer zoom (2x),
# jaggier at fractional zoom
canvas_filter_nearest=0
# multiplier used by canvaszoomin / canvaszoomout / scroll zoom
canvas_zoom_step=1.1
# zoom limits
canvas_zoom_min=0.25
canvas_zoom_max=4.0
# highest client buffer scale requested under zoom: lower = less memory,
# higher = crisper text at high zoom
canvas_buffer_scale_max=2.0
# memory budget for those client buffers (MB); the scale above is lowered
# automatically when the open windows would exceed it (0 = no budget)
canvas_buffer_memory_mb=128
# distance in canvas pixels for canvaspan and canvascenterclient
canvas_pan_step=120
# zoom/pan animation duration in milliseconds (0 disables the animation)
canvas_animation_duration=180
```

> **Note:** with `canvas_scroll_zoom=1`, `CTRL + scroll` is consumed by the
> canvas zoom. `SUPER + scroll` keeps working for your normal `axisbind`
> tag/workspace switching.

The same options exist in `config.toml` under `[global]`.

## Wheel layout

While canvas mode is active, `SUPER + v` (action `canvaswheel`) enters the
wheel layout: open windows are grouped by application (`app_id` on Wayland,
`class` on X11) and each group is placed on a vertex of a regular polygon
around the canvas origin (3 apps = triangle, 4 = square, and so on). Each side
lays its instances out in a compact grid. The camera animates to the focused
side.

- Scroll the mouse wheel (no modifier) to rotate to the next/previous side.
  The first window of that side receives focus.
- `CTRL + s` (action `canvaswheelrelease`) releases the focused window from
  the wheel: it keeps its current canvas position as a free floating window
  and is no longer rearranged.
- `SUPER + v` again (or leaving canvas mode with `CTRL + m`) restores the
  saved window geometries and leaves the wheel.

## Actions

| Action | Description |
| --- | --- |
| `canvaszoomin` | multiply the zoom by `canvas_zoom_step` |
| `canvaszoomout` | divide the zoom by `canvas_zoom_step` |
| `canvaszoomreset` | reset zoom to 1, keep the pan offset |
| `canvasreset` | reset zoom and pan |
| `canvaspan,<dir>` | move the camera by `canvas_pan_step` (`left`, `right`, `up`, `down`) |
| `canvascenterclient` | center the focused window (resets the camera when nothing is focused) |
| `togglecanvas` | switch between the infinite canvas and the normal static layout |
| `focuscycle` | focus the next open window, wrapping around; the camera glides to it |
| `togglefloating` | detach the focused window into free canvas placement, or put it back in the layout (the canvas position is preserved) |

## Notes and limitations

- Zoom is a compositor-side scale. Wayland clients that support
  fractional-scale are asked to render at the next integer multiple of the
  zoom, so zoomed-in windows stay sharp; XWayland clients are still stretched
  and look soft at high zoom.
- Panning with the mouse keeps the cursor free (it is not warped back to the
  grab point) and the camera keeps gliding with inertia after the button is
  released.
- The wallpaper is a single background layer surface in canvas space: it
  moves and scales with the camera like the windows and is never tiled or
  repeated. It is clamped to stay covering the whole viewport: zooming out
  keeps it at 1x instead of shrinking it to the middle of the screen, and its
  pan stops at the border so no background color ever shows around it.
- Fullscreen, maximized and special-workspace windows are not part of the
  canvas; they stay anchored to the output like normal overlays.
- With multiple monitors each monitor transforms its own canvas trees, but all
  of them live in the shared scene graph: panning far may draw one monitor's
  windows over another. Single-monitor setups are unaffected.
- Tiled windows still get their positions from the layout in monitor space; the
  camera is an offset on top. With `canvas_free_windows=1` (default) new
  windows are placed at the viewport instead, and `canvasreset` /
  `canvascenterclient` bring the camera back to the layout island.
