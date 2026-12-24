#ifndef __MANGO_CANVAS_CANVAS_H__
#define __MANGO_CANVAS_CANVAS_H__ 1

#include "mango/common/types.h"
#include <stdbool.h>
#include <stdint.h>

struct wlr_scene_tree;
struct wlr_scene_node;

/*
 * Infinite Canvas
 *
 * Every tag of every monitor owns a camera (pan offset + zoom). The camera
 * transforms the tag's tiled and floating content inside a set of dedicated
 * scene trees, so windows keep their absolute canvas position while the
 * viewport moves over them.
 */

/* Per-monitor lifecycle. */
void canvas_monitor_init(Monitor *m);
void canvas_monitor_finish(Monitor *m);

/* Re-apply the camera. Called once per output frame after layout/animation
 * code updated the scene, so external geometry writes are picked up. */
void canvas_apply_frame(Monitor *m);

/* Re-apply immediately (input handling, reload, ...). */
void canvas_refresh(Monitor *m);
void canvas_refresh_all(void);

/* Camera state of the monitor's current tag. */
double canvas_zoom(const Monitor *m);
double canvas_camera_x(const Monitor *m);
double canvas_camera_y(const Monitor *m);

/* Move the camera by `dx` / `dy` canvas units (positive = right / down). */
void canvas_pan(Monitor *m, double dx, double dy);
void canvas_zoom_by(Monitor *m, double factor);
void canvas_set_zoom(Monitor *m, double zoom);
void canvas_zoom_to(Monitor *m, double zoom, double anchor_sx,
					double anchor_sy);
void canvas_reset_zoom(Monitor *m);
void canvas_reset_camera(Monitor *m);
void canvas_center_client(Monitor *m, Client *c);
void canvas_center_client_animated(Monitor *m, Client *c);
void canvas_stop_inertia(void);

/* Toggle between the infinite canvas and the normal static tiling layout. */
void canvas_set_mode(int32_t enabled);

/* Center the camera on `c` when it mapped outside the current viewport. */
void canvas_ensure_client_visible(Monitor *m, Client *c);

/* Free canvas: place a newly mapped client at the current viewport instead of
 * letting the tiling layout own it. No-op when canvas_free_windows is off or
 * the client is not on the canvas. */
void canvas_place_new_client(Monitor *m, Client *c);

/* Screen <-> canvas coordinate conversion for the monitor's camera. */
void canvas_screen_to_canvas(const Monitor *m, double sx, double sy, double *cx,
							 double *cy);
void canvas_canvas_to_screen(const Monitor *m, double cx, double cy, double *sx,
							 double *sy);

/* Per-tag camera slots (also used when tags are gathered/reset). */
void canvas_camera_reset_slot(Monitor *m, uint32_t tag);
void canvas_camera_copy_slot(Monitor *m, uint32_t dst, uint32_t src);

/* Scene tree a client (or one of its decorations) belongs to for `layer`. */
struct wlr_scene_tree *canvas_layer_for_client(Client *c, uint32_t layer);

/* True when `tree` is one of the monitor's camera-following canvas trees. */
bool canvas_tree_is_canvas(const Monitor *m, const struct wlr_scene_tree *tree);

/* True while the client's scene tree follows the camera. */
bool canvas_client_is_on_canvas(const Client *c);

/* App-group wheel layout (SUPER+M toggles it while on the infinite canvas). */
bool canvas_wheel_is_active(const Monitor *m);
void canvas_wheel_toggle(Monitor *m);
void canvas_wheel_scroll(Monitor *m, int32_t dir);
void canvas_wheel_release(Monitor *m, Client *c);
void canvas_wheel_on_arrange(Monitor *m);
void canvas_wheel_reset(Monitor *m);

/* Pointer drag over empty canvas. */
bool canvas_begin_drag(Monitor *m);
bool canvas_end_drag(void);
bool canvas_drag_motion(double dx, double dy);

#endif
