#include "mango/canvas/canvas.h"
#include "mango/common/log.h"
#include "mango/common/scene_node.h"
#include "mango/common/server.h"
#include "mango/common/util.h"
#include "mango/config/parse.h"
#include "mango/manage/client.h"
#include "mango/manage/monitor.h"
#include <math.h>
#include <stdlib.h>
#include <wlr/types/wlr_cursor.h>

/* Only the tiled and floating content lives on the canvas. Overlays, bars,
 * fullscreen windows and the wallpaper stay anchored to the output. */
static bool canvas_layer_follows_camera(uint32_t layer) {
	return layer == LyrTile || layer == LyrFloat;
}

static double canvas_clamp_zoom(double zoom) {
	double min = config.canvas_zoom_min > 0.0 ? config.canvas_zoom_min : 0.05;
	double max = config.canvas_zoom_max > min ? config.canvas_zoom_max : 8.0;

	if (!isfinite(zoom) || zoom <= 0.0)
		zoom = 1.0;
	return fmin(max, fmax(min, zoom));
}

static bool canvas_camera_slot(const Monitor *m, uint32_t *tag) {
	if (!m || !m->pertag)
		return false;

	uint32_t current = get_mon_curtag(m);
	if (current >= PERTAG_SLOTS)
		return false;

	*tag = current;
	return true;
}

double canvas_zoom(const Monitor *m) {
	uint32_t tag;
	if (!canvas_camera_slot(m, &tag))
		return 1.0;
	return canvas_clamp_zoom(m->pertag->canvas_zoom[tag]);
}

double canvas_camera_x(const Monitor *m) {
	uint32_t tag;
	if (!canvas_camera_slot(m, &tag))
		return 0.0;
	double x = m->pertag->canvas_x[tag];
	return isfinite(x) ? x : 0.0;
}

double canvas_camera_y(const Monitor *m) {
	uint32_t tag;
	if (!canvas_camera_slot(m, &tag))
		return 0.0;
	double y = m->pertag->canvas_y[tag];
	return isfinite(y) ? y : 0.0;
}

/* Canvas zoom is a compositor-side scale: without asking for more pixels the
 * client buffer is stretched and everything looks soft. Announce the effective
 * scale (output scale * zoom) through fractional-scale so supporting clients
 * re-render crisp at the zoomed size. Zooming out needs no extra pixels.
 *
 * The wallpaper-only blur caches a 1x snapshot of the background; under zoom
 * that snapshot is stretched with the scene and becomes a smear, so the blur
 * is re-synced here too (it falls back to per-frame blur while zoomed). */
static void canvas_sync_client_scale(Monitor *m, Client *c) {
	if (!m || !c || !m->wlr_output)
		return;

	float output_scale =
		m->wlr_output->scale > 0 ? m->wlr_output->scale : 1.0f;
	double zoom =
		canvas_client_is_on_canvas(c) ? fmax(1.0, canvas_zoom(m)) : 1.0;
	double raw_zoom =
		canvas_client_is_on_canvas(c) ? canvas_zoom(m) : 1.0;
	/* Zooming out minifies the buffer and softens everything no matter what.
	 * Rendering at 2x and letting the compositor downsample is the closest
	 * to a crisp result (supersampling). */
	if (raw_zoom < 1.0)
		zoom = 2.0;
	float scale = (float)(output_scale * zoom);

	if (fabsf(scale - c->canvas_applied_scale) < 0.01f)
		return;
	c->canvas_applied_scale = scale;

	struct wlr_surface *surface = client_surface(c);
	if (surface && !client_is_x11(c))
		client_set_scale(surface, scale);
	client_sync_blur_optimized(c);
}

void canvas_refresh(Monitor *m) {
	if (!m || !m->pertag || !m->canvas_layers)
		return;

	uint32_t tag;
	if (!canvas_camera_slot(m, &tag))
		return;

	double zoom = canvas_clamp_zoom(m->pertag->canvas_zoom[tag]);
	m->pertag->canvas_zoom[tag] = zoom;

	double camera_x = isfinite(m->pertag->canvas_x[tag])
						  ? m->pertag->canvas_x[tag]
						  : 0.0;
	double camera_y = isfinite(m->pertag->canvas_y[tag])
						  ? m->pertag->canvas_y[tag]
						  : 0.0;
	m->pertag->canvas_x[tag] = camera_x;
	m->pertag->canvas_y[tag] = camera_y;

	int32_t pan_x = (int32_t)llround(-camera_x * zoom);
	int32_t pan_y = (int32_t)llround(-camera_y * zoom);
	int32_t origin_x = m->m.x + m->m.width / 2;
	int32_t origin_y = m->m.y + m->m.height / 2;

	for (uint32_t layer = 0; layer < NUM_LAYERS; layer++) {
		struct wlr_scene_tree *tree = m->canvas_layers[layer];
		if (!tree)
			continue;

		bool follows_camera = canvas_layer_follows_camera(layer);
		if (follows_camera)
			mango_scene_tree_apply_canvas_zoom(tree, zoom, origin_x,
											  origin_y);

		wlr_scene_node_set_position(&tree->node,
									follows_camera ? pan_x : 0,
									follows_camera ? pan_y : 0);
	}

	Client *c;
	wl_list_for_each(c, &server.clients, link) {
		canvas_sync_client_scale(m, c);
		/* Any camera change is a good moment to re-evaluate the scene
		 * visibility of the windows on this canvas: a flag left behind
		 * by an interrupted animation is cleared here instead of
		 * keeping the window hidden until some unrelated event. */
		if (c->mon == m && canvas_client_is_on_canvas(c))
			client_update_visibility(c);
	}
}

void canvas_apply_frame(Monitor *m) { canvas_refresh(m); }

void canvas_refresh_all(void) {
	Monitor *m;
	wl_list_for_each(m, &server.monitors, link)
		canvas_refresh(m);
}

void canvas_monitor_init(Monitor *m) {
	if (!m || !m->pertag)
		return;

	for (uint32_t i = 0; i < PERTAG_SLOTS; i++) {
		if (!isfinite(m->pertag->canvas_zoom[i]) ||
			m->pertag->canvas_zoom[i] <= 0.0)
			m->pertag->canvas_zoom[i] = 1.0;
	}

	m->canvas_layers = calloc(NUM_LAYERS, sizeof(*m->canvas_layers));
	if (!m->canvas_layers)
		mango_error(true, WLR_ERROR, "Failed to allocate canvas layers");

	for (uint32_t layer = 0; layer < NUM_LAYERS; layer++) {
		m->canvas_layers[layer] = wlr_scene_tree_create(server.layers[layer]);
		if (!m->canvas_layers[layer])
			mango_error(true, WLR_ERROR, "Failed to create canvas layer");
	}

	m->canvas_dragging = false;
}

void canvas_monitor_finish(Monitor *m) {
	if (!m)
		return;

	m->canvas_dragging = false;

	if (!m->canvas_layers)
		return;

	for (uint32_t layer = 0; layer < NUM_LAYERS; layer++) {
		if (m->canvas_layers[layer])
			wlr_scene_node_destroy(&m->canvas_layers[layer]->node);
	}
	free(m->canvas_layers);
	m->canvas_layers = NULL;
}

void canvas_pan(Monitor *m, double dx, double dy) {
	uint32_t tag;
	if (!canvas_camera_slot(m, &tag))
		return;

	m->pertag->canvas_x[tag] += dx;
	m->pertag->canvas_y[tag] += dy;
	canvas_refresh(m);
}

void canvas_set_zoom(Monitor *m, double zoom) {
	uint32_t tag;
	if (!canvas_camera_slot(m, &tag))
		return;

	double old = canvas_clamp_zoom(m->pertag->canvas_zoom[tag]);
	double new = canvas_clamp_zoom(zoom);
	if (new == old)
		return;

	/* If the focused window is already lost (camera left it entirely
	 * outside the viewport), recover it first: anchoring would otherwise
	 * preserve its off-screen position forever. */
	if (m->sel && canvas_client_is_on_canvas(m->sel))
		canvas_ensure_client_visible(m, m->sel);

	/* Keep the focused window at the same on-screen position while the
	 * zoom changes. Anchoring at the viewport center pushes windows that
	 * are not exactly centered off-screen when zooming in. */
	if (m->sel && canvas_client_is_on_canvas(m->sel)) {
		double origin_x = m->m.x + m->m.width / 2.0;
		double origin_y = m->m.y + m->m.height / 2.0;
		double cx = m->sel->geom.x + m->sel->geom.width / 2.0;
		double cy = m->sel->geom.y + m->sel->geom.height / 2.0;
		double camx = m->pertag->canvas_x[tag];
		double camy = m->pertag->canvas_y[tag];

		m->pertag->canvas_x[tag] =
			(camx * old + (cx - origin_x) * (new - old)) / new;
		m->pertag->canvas_y[tag] =
			(camy * old + (cy - origin_y) * (new - old)) / new;
	}

	m->pertag->canvas_zoom[tag] = new;
	canvas_refresh(m);
}

void canvas_zoom_by(Monitor *m, double factor) {
	if (!isfinite(factor) || factor <= 0.0)
		return;

	canvas_set_zoom(m, canvas_zoom(m) * factor);
}

void canvas_reset_zoom(Monitor *m) { canvas_set_zoom(m, 1.0); }

void canvas_reset_camera(Monitor *m) {
	uint32_t tag;
	if (!canvas_camera_slot(m, &tag))
		return;

	m->pertag->canvas_x[tag] = 0.0;
	m->pertag->canvas_y[tag] = 0.0;
	m->pertag->canvas_zoom[tag] = 1.0;

	/* A camera reset is meant to recover a lost view: if a window is
	 * focused, show it instead of the bare origin. */
	if (m->sel)
		canvas_center_client(m, m->sel);
	else
		canvas_refresh(m);
}

void canvas_center_client(Monitor *m, Client *c) {
	uint32_t tag;
	if (!c || !canvas_camera_slot(m, &tag))
		return;

	double origin_x = m->m.x + m->m.width / 2.0;
	double origin_y = m->m.y + m->m.height / 2.0;
	double client_x = c->geom.x + c->geom.width / 2.0;
	double client_y = c->geom.y + c->geom.height / 2.0;

	m->pertag->canvas_x[tag] = client_x - origin_x;
	m->pertag->canvas_y[tag] = client_y - origin_y;
	canvas_refresh(m);
}

/* Keep newly mapped windows reachable: when the camera is somewhere else on
 * the canvas, bring it back to the window instead of leaving it off-screen. */
void canvas_ensure_client_visible(Monitor *m, Client *c) {
	if (!m || !c)
		return;

	double left, top, right, bottom;
	canvas_screen_to_canvas(m, m->m.x, m->m.y, &left, &top);
	canvas_screen_to_canvas(m, m->m.x + m->m.width, m->m.y + m->m.height,
						   &right, &bottom);

	bool visible = c->geom.x < right && c->geom.x + c->geom.width > left &&
				   c->geom.y < bottom && c->geom.y + c->geom.height > top;
	if (!visible)
		canvas_center_client(m, c);
}

/* On an infinite tag the layout box is only a small island: new windows are
 * placed freely around the current viewport instead of queuing up in it. */
void canvas_place_new_client(Monitor *m, Client *c) {
	if (!m || !c || !config.canvas_free_windows)
		return;
	if (!canvas_client_is_on_canvas(c) || c->isfullscreen ||
		c->ismaximizescreen || c->isnamedscratchpad)
		return;

	c->isfloating = 1;

	/* A rule that positioned the window wins over the canvas default. */
	if (c->iscustompos)
		return;
	c->iscustompos = 1;

	/* c->geom was already stretched by the tiling layout; keep the size the
	 * client actually asked for. */
	struct wlr_box natural = {0};
	client_get_geometry(c, &natural);
	int32_t width = natural.width > 0 ? natural.width + 2 * (int32_t)c->bw
									 : c->geom.width;
	int32_t height = natural.height > 0 ? natural.height + 2 * (int32_t)c->bw
									   : c->geom.height;
	width = MANGO_MIN(width > 0 ? width : m->m.width / 2, m->m.width);
	height = MANGO_MIN(height > 0 ? height : m->m.height / 2, m->m.height);

	double center_x = 0, center_y = 0;
	canvas_screen_to_canvas(m, m->m.x + m->m.width / 2.0,
							m->m.y + m->m.height / 2.0, &center_x, &center_y);

	int32_t cascade = (m->canvas_spawn_index++ % 10) * 36;
	c->geom = (struct wlr_box){
		.x = (int32_t)llround(center_x) - width / 2 + cascade,
		.y = (int32_t)llround(center_y) - height / 2 + cascade,
		.width = width,
		.height = height,
	};
	c->float_geom = c->geom;
}

void canvas_screen_to_canvas(const Monitor *m, double sx, double sy, double *cx,
							 double *cy) {
	double zoom = canvas_zoom(m);
	double origin_x = m->m.x + m->m.width / 2.0;
	double origin_y = m->m.y + m->m.height / 2.0;

	if (cx)
		*cx = origin_x + (sx - origin_x) / zoom + canvas_camera_x(m);
	if (cy)
		*cy = origin_y + (sy - origin_y) / zoom + canvas_camera_y(m);
}

void canvas_canvas_to_screen(const Monitor *m, double cx, double cy, double *sx,
							 double *sy) {
	double zoom = canvas_zoom(m);
	double origin_x = m->m.x + m->m.width / 2.0;
	double origin_y = m->m.y + m->m.height / 2.0;

	if (sx)
		*sx = origin_x + (cx - origin_x) * zoom - canvas_camera_x(m) * zoom;
	if (sy)
		*sy = origin_y + (cy - origin_y) * zoom - canvas_camera_y(m) * zoom;
}

struct wlr_scene_tree *canvas_layer_for_client(Client *c, uint32_t layer) {
	if (c && c->mon && c->mon->canvas_layers && layer < NUM_LAYERS &&
		canvas_layer_follows_camera(layer) && c->mon->canvas_layers[layer])
		return c->mon->canvas_layers[layer];

	return server.layers[layer];
}

bool canvas_tree_is_canvas(const Monitor *m,
						   const struct wlr_scene_tree *tree) {
	if (!m || !tree || !m->canvas_layers)
		return false;

	return tree == m->canvas_layers[LyrTile] ||
		   tree == m->canvas_layers[LyrFloat];
}

bool canvas_client_is_on_canvas(const Client *c) {
	if (!c || !c->mon || !c->mon->canvas_layers || !c->scene)
		return false;

	struct wlr_scene_tree *parent = c->scene->node.parent;
	return parent == c->mon->canvas_layers[LyrTile] ||
		   parent == c->mon->canvas_layers[LyrFloat];
}

void canvas_camera_reset_slot(Monitor *m, uint32_t tag) {
	if (!m || !m->pertag || tag >= PERTAG_SLOTS)
		return;

	m->pertag->canvas_x[tag] = 0.0;
	m->pertag->canvas_y[tag] = 0.0;
	m->pertag->canvas_zoom[tag] = 1.0;
}

void canvas_camera_copy_slot(Monitor *m, uint32_t dst, uint32_t src) {
	if (!m || !m->pertag || dst >= PERTAG_SLOTS || src >= PERTAG_SLOTS)
		return;

	m->pertag->canvas_x[dst] = m->pertag->canvas_x[src];
	m->pertag->canvas_y[dst] = m->pertag->canvas_y[src];
	m->pertag->canvas_zoom[dst] = m->pertag->canvas_zoom[src];
}

static Monitor *canvas_drag_monitor(void) {
	Monitor *m;
	wl_list_for_each(m, &server.monitors, link) {
		if (m->canvas_dragging)
			return m;
	}
	return NULL;
}

bool canvas_begin_drag(Monitor *m) {
	if (!config.canvas_mouse_pan || !m || m->canvas_dragging ||
		canvas_drag_monitor())
		return false;

	m->canvas_dragging = true;
	m->canvas_drag_screen_x = server.cursor->x;
	m->canvas_drag_screen_y = server.cursor->y;
	return true;
}

bool canvas_end_drag(void) {
	Monitor *m = canvas_drag_monitor();
	if (!m)
		return false;

	m->canvas_dragging = false;
	return true;
}

bool canvas_drag_motion(double dx, double dy) {
	Monitor *m = canvas_drag_monitor();
	if (!m)
		return false;

	double zoom = canvas_zoom(m);
	if (!isfinite(zoom) || zoom <= 0.0)
		zoom = 1.0;

	canvas_pan(m, -dx / zoom, -dy / zoom);

	/* Keep the pointer at the grab point so the drag never stops at an
	 * output edge; the canvas moves instead of the cursor. */
	wlr_cursor_warp_closest(server.cursor, NULL, m->canvas_drag_screen_x,
						   m->canvas_drag_screen_y);
	return true;
}
