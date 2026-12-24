#include "mango/canvas/canvas.h"
#include "mango/animation/client.h"
#include "mango/common/log.h"
#include "mango/common/scene_node.h"
#include "mango/common/server.h"
#include "mango/common/util.h"
#include "mango/config/parse.h"
#include "mango/layout/arrange.h"
#include "mango/manage/client.h"
#include "mango/manage/layer.h"
#include "mango/manage/monitor.h"
#include <math.h>
#include <stdlib.h>
#include <time.h>
#include <scenefx/types/wlr_scene.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_layer_shell_v1.h>

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

/* Tiled/floating content and the wallpaper live in canvas space; overlays,
 * bars and fullscreen windows stay anchored to the output. */
static bool canvas_layer_follows_camera(uint32_t layer) {
	return layer == LyrTile || layer == LyrFloat || layer == LyrBg;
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
	if (!config.canvas_mode || !canvas_camera_slot(m, &tag))
		return 1.0;
	return canvas_clamp_zoom(m->pertag->canvas_zoom[tag]);
}

double canvas_camera_x(const Monitor *m) {
	uint32_t tag;
	if (!config.canvas_mode || !canvas_camera_slot(m, &tag))
		return 0.0;
	double x = m->pertag->canvas_x[tag];
	return isfinite(x) ? x : 0.0;
}

double canvas_camera_y(const Monitor *m) {
	uint32_t tag;
	if (!config.canvas_mode || !canvas_camera_slot(m, &tag))
		return 0.0;
	double y = m->pertag->canvas_y[tag];
	return isfinite(y) ? y : 0.0;
}

static uint64_t canvas_now_ms(void) {
	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	return (uint64_t)now.tv_sec * 1000 + (uint64_t)now.tv_nsec / 1000000;
}

/* Canvas zoom is a compositor-side scale: without asking for more pixels the
 * client buffer is stretched and everything looks soft. Announce the effective
 * scale (output scale * zoom) through fractional-scale so supporting clients
 * re-render crisp at the zoomed size. Zooming out needs no extra pixels.
 *
 * The wallpaper-only blur caches a 1x snapshot of the background; under zoom
 * that snapshot is stretched with the scene and becomes a smear, so the blur
 * is re-synced here too (it falls back to per-frame blur while zoomed). */
/* Buffer scale is quantized to whole steps above 1x. The client re-renders
 * whenever the announced scale changes, and chasing every fractional step of
 * a smooth zoom keeps it permanently one step behind (soft text). Rendering at
 * the next integer multiple and minifying stays sharp with far less churn. */
static double canvas_buffer_zoom(double raw_zoom, double max_scale) {
	if (!isfinite(raw_zoom) || raw_zoom <= 0.0)
		return 1.0;
	if (max_scale < 1.0)
		max_scale = 1.0;
	if (raw_zoom < 0.999)
		return fmin(2.0, max_scale); /* supersample when minified */
	if (raw_zoom <= 1.0)
		return 1.0;
	double zoom = ceil(raw_zoom - 0.001);
	return fmin(zoom, max_scale);
}

/* Effective upper bound for the client buffer scale: the configured maximum,
 * reduced when the total canvas surface area would exceed the client buffer
 * memory budget. Area grows with the square of the scale, so the allowed
 * scale is sqrt(budget / base area), rounded down to quarter steps so it
 * changes rarely (each change forces the clients to re-render). */
static double canvas_buffer_scale_cap(void) {
	double cap = config.canvas_buffer_scale_max > 0
					 ? config.canvas_buffer_scale_max
					 : 2.0;
	if (config.canvas_buffer_memory_mb <= 0.0)
		return cap;

	double total_px = 0.0;
	Client *c;
	wl_list_for_each(c, &server.clients, link) {
		if (!c->mon || !c->scene || !canvas_client_is_on_canvas(c))
			continue;
		struct wlr_surface *surface = client_surface(c);
		if (!surface || surface->current.width <= 0 ||
			surface->current.height <= 0)
			continue;
		total_px += (double)surface->current.width *
					(double)surface->current.height;
	}
	if (total_px <= 0.0)
		return cap;

	double budget_px = config.canvas_buffer_memory_mb * 1024.0 * 1024.0 / 4.0;
	double by_budget = sqrt(budget_px / total_px);
	by_budget = floor(by_budget * 4.0) / 4.0;
	if (by_budget < 1.0)
		by_budget = 1.0;
	return fmin(cap, by_budget);
}

static void canvas_sync_client_scale(Monitor *m, Client *c,
									 double max_scale) {
	if (!m || !c || !m->wlr_output)
		return;

	float output_scale =
		m->wlr_output->scale > 0 ? m->wlr_output->scale : 1.0f;
	double current_zoom = canvas_zoom(m);
	double raw_zoom =
		canvas_client_is_on_canvas(c) ? current_zoom : 1.0;
	double zoom = canvas_buffer_zoom(raw_zoom, max_scale);

	uint32_t tag;
	if (canvas_client_is_on_canvas(c) && m->canvas_anim_active &&
		canvas_camera_slot(m, &tag) && m->canvas_anim_tag == tag) {
		/* Keep the buffer at the sharper end of the animation while the
		 * camera moves; the client does not re-render every frame and at
		 * the final frame it settles at the exact zoom scale. */
		zoom = fmax(zoom,
					canvas_buffer_zoom(m->canvas_anim_scale_hold, max_scale));
	}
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

	bool enabled = config.canvas_mode != 0;
	double zoom = 1.0;
	double camera_x = 0.0;
	double camera_y = 0.0;

	if (enabled) {
		zoom = canvas_clamp_zoom(m->pertag->canvas_zoom[tag]);
		m->pertag->canvas_zoom[tag] = zoom;

		camera_x = isfinite(m->pertag->canvas_x[tag])
					   ? m->pertag->canvas_x[tag]
					   : 0.0;
		camera_y = isfinite(m->pertag->canvas_y[tag])
					   ? m->pertag->canvas_y[tag]
					   : 0.0;
		m->pertag->canvas_x[tag] = camera_x;
		m->pertag->canvas_y[tag] = camera_y;
	}

	/*
	 * Every node transform is damage-tracked by wlroots, but a frame whose
	 * commit fails (or an interrupted animation) can leave parts of the
	 * screen showing content from an older camera, mixed with the new one.
	 * Whenever the camera changes, damage the whole output so the next
	 * frame repaints everything at the current zoom.
	 */
	if (!m->canvas_camera_valid || m->canvas_camera_zoom != zoom ||
		m->canvas_camera_x != camera_x || m->canvas_camera_y != camera_y) {
		m->canvas_camera_valid = true;
		m->canvas_camera_zoom = zoom;
		m->canvas_camera_x = camera_x;
		m->canvas_camera_y = camera_y;
		if (m->scene_output) {
			wlr_damage_ring_add_whole(&m->scene_output->damage_ring);
			wlr_output_schedule_frame(m->wlr_output);
		}
	}

	int32_t pan_x = (int32_t)llround(-camera_x * zoom);
	int32_t pan_y = (int32_t)llround(-camera_y * zoom);
	int32_t origin_x = m->m.x + m->m.width / 2;
	int32_t origin_y = m->m.y + m->m.height / 2;

	for (uint32_t layer = 0; layer < NUM_LAYERS; layer++) {
		struct wlr_scene_tree *tree = m->canvas_layers[layer];
		if (!tree)
			continue;

		/*
		 * The wallpaper follows the camera like the windows, but it must
		 * never shrink inside the viewport: zooming out would leave it
		 * sitting in the middle of the screen surrounded by the root
		 * color. Keep its scale at the covering size (never below 1x) and
		 * limit its pan so its edges cannot enter the screen. Zoomed in,
		 * it still moves and scales exactly with the camera until the
		 * clamp stops it at the border.
		 */
		if (layer == LyrBg) {
			double bg_zoom = zoom > 1.0 ? zoom : 1.0;
			mango_scene_tree_apply_canvas_zoom(tree, bg_zoom, origin_x,
											  origin_y);
			double slack_x = (bg_zoom - 1.0) * m->m.width / 2.0;
			double slack_y = (bg_zoom - 1.0) * m->m.height / 2.0;
			int32_t bg_x = (int32_t)llround(
				fmin(slack_x, fmax(-slack_x, (double)pan_x)));
			int32_t bg_y = (int32_t)llround(
				fmin(slack_y, fmax(-slack_y, (double)pan_y)));
			wlr_scene_node_set_position(&tree->node, bg_x, bg_y);
			continue;
		}

		bool follows_camera = canvas_layer_follows_camera(layer);
		if (follows_camera)
			mango_scene_tree_apply_canvas_zoom(tree, zoom, origin_x,
											  origin_y);

		wlr_scene_node_set_position(&tree->node,
									follows_camera ? pan_x : 0,
									follows_camera ? pan_y : 0);
	}

	Client *c;
	double max_scale = canvas_buffer_scale_cap();
	wl_list_for_each(c, &server.clients, link) {
		if (c->mon != m)
			continue;
		canvas_sync_client_scale(m, c, max_scale);
		/* Any camera change is a good moment to re-evaluate the scene
		 * visibility of the windows on this canvas: a flag left behind
		 * by an interrupted animation is cleared here instead of
		 * keeping the window hidden until some unrelated event. */
		if (canvas_client_is_on_canvas(c))
			client_update_visibility(c);
	}
}

static void canvas_anim_step(Monitor *m) {
	if (!m || !m->canvas_anim_active)
		return;

	uint32_t tag;
	if (!config.canvas_mode || !canvas_camera_slot(m, &tag) ||
		tag != m->canvas_anim_tag) {
		m->canvas_anim_active = false;
		return;
	}

	uint64_t now = canvas_now_ms();
	double elapsed =
		now > m->canvas_anim_start_ms ? (double)(now - m->canvas_anim_start_ms)
									  : 0.0;
	double t = m->canvas_anim_duration_ms > 0
				   ? elapsed / (double)m->canvas_anim_duration_ms
				   : 1.0;
	if (t < 0.0)
		t = 0.0;
	if (t > 1.0)
		t = 1.0;
	/* Ease-out cubic: quick response, soft landing without a jump. */
	double e = 1.0 - pow(1.0 - t, 3.0);

	if (m->canvas_anim_pan_only) {
		m->pertag->canvas_x[tag] =
			m->canvas_anim_from_x +
			(m->canvas_anim_to_x - m->canvas_anim_from_x) * e;
		m->pertag->canvas_y[tag] =
			m->canvas_anim_from_y +
			(m->canvas_anim_to_y - m->canvas_anim_from_y) * e;
		if (t >= 1.0) {
			m->canvas_anim_active = false;
			m->pertag->canvas_x[tag] = m->canvas_anim_to_x;
			m->pertag->canvas_y[tag] = m->canvas_anim_to_y;
		}
		return;
	}

	double from = m->canvas_anim_from_zoom;
	double to = m->canvas_anim_to_zoom;
	double z = from + (to - from) * e;
	if (z <= 0.0)
		z = to;

	double origin_x = m->m.x + m->m.width / 2.0;
	double origin_y = m->m.y + m->m.height / 2.0;
	double ax = m->canvas_anim_anchor_x - origin_x;
	double ay = m->canvas_anim_anchor_y - origin_y;

	m->pertag->canvas_zoom[tag] = z;
	m->pertag->canvas_x[tag] =
		m->canvas_anim_from_x + ax * (1.0 / from - 1.0 / z);
	m->pertag->canvas_y[tag] =
		m->canvas_anim_from_y + ay * (1.0 / from - 1.0 / z);

	if (t >= 1.0) {
		m->canvas_anim_active = false;
		m->pertag->canvas_zoom[tag] = to;
		m->pertag->canvas_x[tag] =
			m->canvas_anim_from_x + ax * (1.0 / from - 1.0 / to);
		m->pertag->canvas_y[tag] =
			m->canvas_anim_from_y + ay * (1.0 / from - 1.0 / to);
	}
}

static void canvas_inertia_step(Monitor *m) {
	if (!m || !m->canvas_inertia_active)
		return;

	uint32_t tag;
	if (!config.canvas_mode || !canvas_camera_slot(m, &tag)) {
		m->canvas_inertia_active = false;
		return;
	}

	uint64_t now = canvas_now_ms();
	double dt = m->canvas_inertia_last_ms && now > m->canvas_inertia_last_ms
					? (double)(now - m->canvas_inertia_last_ms) / 1000.0
					: 0.0;
	m->canvas_inertia_last_ms = now;
	if (dt <= 0.0)
		return;
	if (dt > 0.05)
		dt = 0.05;

	double speed = hypot(m->canvas_inertia_vx, m->canvas_inertia_vy);
	if (speed < 18.0 || now - m->canvas_inertia_start_ms > 3500) {
		m->canvas_inertia_active = false;
		m->canvas_inertia_vx = 0.0;
		m->canvas_inertia_vy = 0.0;
		return;
	}

	m->pertag->canvas_x[tag] += m->canvas_inertia_vx * dt;
	m->pertag->canvas_y[tag] += m->canvas_inertia_vy * dt;
	double damping = exp(-1.9 * dt);
	m->canvas_inertia_vx *= damping;
	m->canvas_inertia_vy *= damping;
}

void canvas_apply_frame(Monitor *m) {
	if (!m)
		return;
	bool was_active = m->canvas_anim_active || m->canvas_inertia_active;
	canvas_inertia_step(m);
	canvas_anim_step(m);
	canvas_refresh(m);
	bool active = m->canvas_anim_active || m->canvas_inertia_active;
	if (was_active && !active)
		mango_heap_trim();
	if (active && m->wlr_output)
		wlr_output_schedule_frame(m->wlr_output);
}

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
	if (!config.canvas_mode || !canvas_camera_slot(m, &tag))
		return;

	/* A keyboard pan (or any pan outside the drag) takes over from a glide. */
	if (!m->canvas_dragging) {
		m->canvas_inertia_active = false;
		m->canvas_inertia_vx = 0.0;
		m->canvas_inertia_vy = 0.0;
	}
	m->canvas_anim_active = false;
	m->pertag->canvas_x[tag] += dx;
	m->pertag->canvas_y[tag] += dy;
	canvas_refresh(m);
}

static void canvas_set_zoom_instant(Monitor *m, uint32_t tag, double current,
									double target, double anchor_x,
									double anchor_y) {
	double origin_x = m->m.x + m->m.width / 2.0;
	double origin_y = m->m.y + m->m.height / 2.0;
	double camx = isfinite(m->pertag->canvas_x[tag])
					  ? m->pertag->canvas_x[tag]
					  : 0.0;
	double camy = isfinite(m->pertag->canvas_y[tag])
					  ? m->pertag->canvas_y[tag]
					  : 0.0;
	double ax = anchor_x - origin_x;
	double ay = anchor_y - origin_y;

	if (current > 0.0 && target > 0.0) {
		m->pertag->canvas_x[tag] =
			camx + ax * (1.0 / current - 1.0 / target);
		m->pertag->canvas_y[tag] =
			camy + ay * (1.0 / current - 1.0 / target);
	}
	m->pertag->canvas_zoom[tag] = target;
	m->canvas_anim_active = false;
	canvas_refresh(m);
}

void canvas_zoom_to(Monitor *m, double zoom, double anchor_sx,
					double anchor_sy) {
	uint32_t tag;
	if (!config.canvas_mode || !canvas_camera_slot(m, &tag))
		return;

	double current = canvas_clamp_zoom(m->pertag->canvas_zoom[tag]);
	double target = canvas_clamp_zoom(zoom);

	if (!isfinite(anchor_sx) || !isfinite(anchor_sy)) {
		anchor_sx = m->m.x + m->m.width / 2.0;
		anchor_sy = m->m.y + m->m.height / 2.0;
	}

	if (fabs(target - current) < 0.000001) {
		if (m->canvas_anim_active && m->canvas_anim_tag == tag)
			canvas_set_zoom_instant(m, tag, current, target, anchor_sx,
									anchor_sy);
		return;
	}

	uint32_t duration = config.canvas_animation_duration;
	if (duration == 0) {
		canvas_set_zoom_instant(m, tag, current, target, anchor_sx,
								anchor_sy);
		return;
	}

	double camx = isfinite(m->pertag->canvas_x[tag])
					  ? m->pertag->canvas_x[tag]
					  : 0.0;
	double camy = isfinite(m->pertag->canvas_y[tag])
					  ? m->pertag->canvas_y[tag]
					  : 0.0;

	m->canvas_inertia_active = false;
	m->canvas_anim_active = true;
	m->canvas_anim_tag = tag;
	m->canvas_anim_pan_only = false;
	m->canvas_anim_start_ms = canvas_now_ms();
	m->canvas_anim_duration_ms = duration;
	m->canvas_anim_from_zoom = current;
	m->canvas_anim_to_zoom = target;
	m->canvas_anim_from_x = camx;
	m->canvas_anim_from_y = camy;
	m->canvas_anim_anchor_x = anchor_sx;
	m->canvas_anim_anchor_y = anchor_sy;
	m->canvas_anim_scale_hold = fmax(1.0, fmax(current, target));

	/* Apply the first frame right away and keep requesting frames until the
	 * animation lands. */
	canvas_refresh(m);
	if (m->wlr_output)
		wlr_output_schedule_frame(m->wlr_output);
}

void canvas_set_zoom(Monitor *m, double zoom) {
	if (!m || !config.canvas_mode)
		return;

	double ax = m->m.x + m->m.width / 2.0;
	double ay = m->m.y + m->m.height / 2.0;
	if (server.cursor &&
		monitor_at_point(server.cursor->x, server.cursor->y) == m) {
		ax = server.cursor->x;
		ay = server.cursor->y;
	}
	canvas_zoom_to(m, zoom, ax, ay);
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

	m->canvas_anim_active = false;
	m->canvas_inertia_active = false;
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

	m->canvas_anim_active = false;
	m->canvas_inertia_active = false;
	m->pertag->canvas_x[tag] = client_x - origin_x;
	m->pertag->canvas_y[tag] = client_y - origin_y;
	canvas_refresh(m);
}

/* Same as canvas_center_client, but the camera glides to the window instead of
 * teleporting. Used by Ctrl+F so switching focus pans smoothly. */
void canvas_center_client_animated(Monitor *m, Client *c) {
	uint32_t tag;
	if (!c || !config.canvas_mode || !canvas_camera_slot(m, &tag))
		return;

	double origin_x = m->m.x + m->m.width / 2.0;
	double origin_y = m->m.y + m->m.height / 2.0;
	double target_x = c->geom.x + c->geom.width / 2.0 - origin_x;
	double target_y = c->geom.y + c->geom.height / 2.0 - origin_y;

	double from_x = isfinite(m->pertag->canvas_x[tag])
						? m->pertag->canvas_x[tag]
						: 0.0;
	double from_y = isfinite(m->pertag->canvas_y[tag])
						? m->pertag->canvas_y[tag]
						: 0.0;
	uint32_t duration = config.canvas_animation_duration;

	if (fabs(target_x - from_x) < 0.5 && fabs(target_y - from_y) < 0.5) {
		m->canvas_anim_active = false;
		m->pertag->canvas_x[tag] = target_x;
		m->pertag->canvas_y[tag] = target_y;
		return;
	}

	if (duration == 0) {
		m->canvas_anim_active = false;
		m->pertag->canvas_x[tag] = target_x;
		m->pertag->canvas_y[tag] = target_y;
		canvas_refresh(m);
		return;
	}

	double zoom = canvas_zoom(m);
	m->canvas_inertia_active = false;
	m->canvas_anim_active = true;
	m->canvas_anim_tag = tag;
	m->canvas_anim_pan_only = true;
	m->canvas_anim_start_ms = canvas_now_ms();
	m->canvas_anim_duration_ms = duration;
	m->canvas_anim_from_x = from_x;
	m->canvas_anim_from_y = from_y;
	m->canvas_anim_to_x = target_x;
	m->canvas_anim_to_y = target_y;
	m->canvas_anim_from_zoom = zoom;
	m->canvas_anim_to_zoom = zoom;
	m->canvas_anim_scale_hold = zoom;

	canvas_refresh(m);
	if (m->wlr_output)
		wlr_output_schedule_frame(m->wlr_output);
}

/* Keep newly mapped windows reachable: when the camera is somewhere else on
 * the canvas, bring it back to the window instead of leaving it off-screen. */
void canvas_ensure_client_visible(Monitor *m, Client *c) {
	if (!m || !c || !config.canvas_mode)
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
	if (!m || !c || !config.canvas_mode || !config.canvas_free_windows)
		return;
	if (!canvas_client_is_on_canvas(c) || c->isfullscreen ||
		c->ismaximizescreen || c->isnamedscratchpad)
		return;

	c->isfloating = 1;
	c->canvas_auto_free = 1;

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

	/* The client tree may be nested deeper than the canvas layer itself
	 * (groups, drag cards, ...), so walk the whole parent chain. */
	struct wlr_scene_node *node = &c->scene->node;
	while (node) {
		struct wlr_scene_tree *tile = c->mon->canvas_layers[LyrTile];
		struct wlr_scene_tree *floating = c->mon->canvas_layers[LyrFloat];
		if ((tile && node == &tile->node) ||
			(floating && node == &floating->node))
			return true;
		node = node->parent ? &node->parent->node : NULL;
	}
	return false;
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
	if (!config.canvas_mode || !config.canvas_mouse_pan || !m ||
		m->canvas_dragging || canvas_drag_monitor())
		return false;

	m->canvas_dragging = true;
	m->canvas_drag_last_ms = canvas_now_ms();
	m->canvas_drag_total_x = 0.0;
	m->canvas_drag_total_y = 0.0;
	m->canvas_drag_pending_x = 0.0;
	m->canvas_drag_pending_y = 0.0;
	m->canvas_drag_moved = false;
	m->canvas_drag_last_motion_ms = m->canvas_drag_last_ms;
	m->canvas_inertia_active = false;
	m->canvas_inertia_vx = 0.0;
	m->canvas_inertia_vy = 0.0;
	m->canvas_inertia_peak_vx = 0.0;
	m->canvas_inertia_peak_vy = 0.0;
	return true;
}

bool canvas_end_drag(void) {
	Monitor *m = canvas_drag_monitor();
	if (!m)
		return false;

	m->canvas_dragging = false;

	uint64_t now = canvas_now_ms();
	/* Ice-cube inertia: only glide when the button is released while the
	 * pointer is still moving. If the hand stopped before letting go (or
	 * never moved), the canvas stays exactly where it is. A flick that
	 * ended earlier never contributes momentum. */
	bool moving_at_release =
		m->canvas_drag_moved && m->canvas_drag_last_motion_ms &&
		now - m->canvas_drag_last_motion_ms <= 100;
	double speed = hypot(m->canvas_inertia_vx, m->canvas_inertia_vy);
	if (!moving_at_release || speed < 30.0) {
		m->canvas_inertia_vx = 0.0;
		m->canvas_inertia_vy = 0.0;
		return true;
	}
	/* Calmer launch: the same throw glides noticeably slower. */
	const double glide_scale = 0.6;
	m->canvas_inertia_vx *= glide_scale;
	m->canvas_inertia_vy *= glide_scale;
	speed *= glide_scale;
	/* Very fast flicks would fly across the whole canvas: cap the launch
	 * speed while keeping the direction. */
	const double max_speed = 4200.0;
	if (speed > max_speed) {
		double scale = max_speed / speed;
		m->canvas_inertia_vx *= scale;
		m->canvas_inertia_vy *= scale;
	}
	m->canvas_inertia_active = true;
	m->canvas_inertia_last_ms = now;
	m->canvas_inertia_start_ms = now;
	if (m->wlr_output)
		wlr_output_schedule_frame(m->wlr_output);
	return true;
}

void canvas_stop_inertia(void) {
	Monitor *m;
	wl_list_for_each(m, &server.monitors, link) {
		m->canvas_inertia_active = false;
		m->canvas_inertia_vx = 0.0;
		m->canvas_inertia_vy = 0.0;
	}
}

void canvas_set_mode(int32_t enabled) {
	bool want = enabled != 0;
	if ((config.canvas_mode != 0) == want)
		return;

	config.canvas_mode = want ? 1 : 0;

	Monitor *m;
	if (!want) {
		wl_list_for_each(m, &server.monitors, link)
			canvas_wheel_reset(m);
	}
	wl_list_for_each(m, &server.monitors, link) {
		m->canvas_anim_active = false;
		m->canvas_dragging = false;
		m->canvas_inertia_active = false;
		m->canvas_inertia_vx = 0.0;
		m->canvas_inertia_vy = 0.0;
	}

	Client *c;
	if (!want) {
		/* Leaving the canvas: bring the automatically floated windows back
		 * into the normal tiling layouts. */
		wl_list_for_each(c, &server.clients, link) {
			if (!c || !c->mon || !c->canvas_auto_free)
				continue;
			if (c->isfloating)
				client_set_floating(c, 0, false);
		}
		wl_list_for_each(m, &server.monitors, link) {
			if (!m->wlr_output->enabled)
				continue;
			arrange(m, false, false);
		}
	} else {
		/* Back to the infinite canvas: restore the free positions of the
		 * windows that were floated by the canvas. */
		wl_list_for_each(c, &server.clients, link) {
			if (!c || !c->mon || !c->canvas_auto_free)
				continue;
			if (c->isfullscreen || c->ismaximizescreen)
				continue;
			if (!c->isfloating) {
				if (c->float_geom.width > 0 && c->float_geom.height > 0)
					c->geom = c->float_geom;
				client_set_floating(c, 1, false);
			}
		}
		wl_list_for_each(m, &server.monitors, link) {
			if (!m->wlr_output->enabled)
				continue;
			arrange(m, false, false);
		}
	}

	canvas_refresh_all();
	request_fresh_all_monitors();
}

bool canvas_drag_motion(double dx, double dy) {
	Monitor *m = canvas_drag_monitor();
	if (!m || !config.canvas_mode)
		return false;

	double zoom = canvas_zoom(m);
	if (!isfinite(zoom) || zoom <= 0.0)
		zoom = 1.0;

	canvas_pan(m, -dx / zoom, -dy / zoom);

	/* Track the pan velocity for the inertial glide after release. The
	 * cursor is left alone: it moves with the hand and stays behind once
	 * the canvas keeps sliding. */
	uint64_t now = canvas_now_ms();
	m->canvas_drag_total_x += -dx / zoom;
	m->canvas_drag_total_y += -dy / zoom;
	m->canvas_drag_pending_x += -dx / zoom;
	m->canvas_drag_pending_y += -dy / zoom;
	if (dx != 0.0 || dy != 0.0) {
		m->canvas_drag_moved = true;
		m->canvas_drag_last_motion_ms = now;
	}

	/* Events are often coalesced (several arrive with the same timestamp);
	 * accumulate their delta and only take a sample after a few
	 * milliseconds so the velocity never spikes from a near-zero dt. When
	 * the cursor reaches an output edge the delta becomes zero even though
	 * the hand keeps pushing, so the last real sample is kept. */
	double sample_dt = m->canvas_drag_last_ms && now > m->canvas_drag_last_ms
						   ? (double)(now - m->canvas_drag_last_ms) / 1000.0
						   : 0.0;
	if (sample_dt >= 0.004) {
		double vx = m->canvas_drag_pending_x / sample_dt;
		double vy = m->canvas_drag_pending_y / sample_dt;
		m->canvas_drag_pending_x = 0.0;
		m->canvas_drag_pending_y = 0.0;
		m->canvas_drag_last_ms = now;
		m->canvas_inertia_vx = m->canvas_inertia_vx * 0.3 + vx * 0.7;
		m->canvas_inertia_vy = m->canvas_inertia_vy * 0.3 + vy * 0.7;
	}
	return true;
}

/* ------------------------------------------------------------------------- *
 * Canvas wheel layout
 *
 * Groups the visible windows of a tag by application (app_id / X11 class) and
 * places each group on a vertex of a polygon around the canvas origin. The
 * camera jumps between vertices; the mouse wheel rotates the active side and
 * Ctrl+S releases the focused window from the wheel so it stays free.
 * ------------------------------------------------------------------------- */

typedef struct WheelGroup {
	const char *appid;
	Client **clients;
	int32_t count, cap;
} WheelGroup;

static int canvas_wheel_group_cmp(const void *a, const void *b) {
	const WheelGroup *ga = a, *gb = b;
	return strcmp(ga->appid, gb->appid);
}

static bool canvas_wheel_client_eligible(Monitor *m, Client *c) {
	if (!c || c->mon != m || c->iskilling || c->canvas_wheel_released)
		return false;
	if (!client_surface(c) || !client_surface(c)->mapped)
		return false;
	if (client_is_unmanaged(c) || client_is_x11_popup(c))
		return false;
	if (c->isfullscreen || c->ismaximizescreen || c->isminimized)
		return false;
	if (c->is_in_scratchpad || c == server.grab_client)
		return false;
	if (!VISIBLEON(c, m))
		return false;
	return true;
}

static void canvas_wheel_free_groups(WheelGroup *groups, int32_t n) {
	if (!groups)
		return;
	for (int32_t i = 0; i < n; i++)
		free(groups[i].clients);
	free(groups);
}

static int32_t canvas_wheel_collect(Monitor *m, WheelGroup **out) {
	WheelGroup *groups = NULL;
	int32_t n = 0, cap = 0;

	Client *c;
	wl_list_for_each(c, &server.clients, link) {
		if (!canvas_wheel_client_eligible(m, c))
			continue;
		const char *appid = client_get_appid(c);
		if (!appid || !*appid)
			appid = "app";
		int32_t idx = -1;
		for (int32_t i = 0; i < n; i++) {
			if (strcmp(groups[i].appid, appid) == 0) {
				idx = i;
				break;
			}
		}
		if (idx < 0) {
			if (n == cap) {
				cap = cap ? cap * 2 : 8;
				WheelGroup *ng = realloc(groups, cap * sizeof(*ng));
				if (!ng)
					break;
				groups = ng;
			}
			idx = n++;
			groups[idx] = (WheelGroup){
				.appid = appid,
				.clients = NULL,
				.count = 0,
				.cap = 0,
			};
		}
		WheelGroup *g = &groups[idx];
		if (g->count == g->cap) {
			int32_t nc = g->cap ? g->cap * 2 : 4;
			Client **cl = realloc(g->clients, nc * sizeof(*cl));
			if (!cl)
				continue;
			g->clients = cl;
			g->cap = nc;
		}
		g->clients[g->count++] = c;
	}
	/* Keep the side order stable (alphabetical by app id) so releasing a
	 * window from the wheel does not shuffle the remaining sides. */
	if (n > 1)
		qsort(groups, n, sizeof(*groups), canvas_wheel_group_cmp);
	*out = groups;
	return n;
}

static void canvas_anim_pan_target(Monitor *m, double target_x,
								   double target_y, bool animate) {
	uint32_t tag;
	if (!m || !config.canvas_mode || !canvas_camera_slot(m, &tag))
		return;

	double from_x = isfinite(m->pertag->canvas_x[tag])
						? m->pertag->canvas_x[tag]
						: 0.0;
	double from_y = isfinite(m->pertag->canvas_y[tag])
						? m->pertag->canvas_y[tag]
						: 0.0;
	uint32_t duration = animate ? config.canvas_animation_duration : 0;

	if (duration == 0 || (fabs(target_x - from_x) < 0.5 &&
						  fabs(target_y - from_y) < 0.5)) {
		m->canvas_anim_active = false;
		m->canvas_inertia_active = false;
		m->canvas_inertia_vx = 0.0;
		m->canvas_inertia_vy = 0.0;
		m->pertag->canvas_x[tag] = target_x;
		m->pertag->canvas_y[tag] = target_y;
		canvas_refresh(m);
		return;
	}

	double zoom = canvas_zoom(m);
	m->canvas_inertia_active = false;
	m->canvas_anim_active = true;
	m->canvas_anim_tag = tag;
	m->canvas_anim_pan_only = true;
	m->canvas_anim_start_ms = canvas_now_ms();
	m->canvas_anim_duration_ms = duration;
	m->canvas_anim_from_x = from_x;
	m->canvas_anim_from_y = from_y;
	m->canvas_anim_to_x = target_x;
	m->canvas_anim_to_y = target_y;
	m->canvas_anim_from_zoom = zoom;
	m->canvas_anim_to_zoom = zoom;
	m->canvas_anim_scale_hold = zoom;

	canvas_refresh(m);
	if (m->wlr_output)
		wlr_output_schedule_frame(m->wlr_output);
}

bool canvas_wheel_is_active(const Monitor *m) {
	return m && config.canvas_mode && m->canvas_wheel_active;
}

static void canvas_wheel_restore_clients(Monitor *m, bool restore_geom) {
	if (!m)
		return;
	Client *c;
	wl_list_for_each(c, &server.clients, link) {
		if (c->mon != m)
			continue;
		if (restore_geom && c->canvas_wheel_saved &&
			!c->canvas_wheel_released &&
			c->canvas_wheel_saved_geom.width > 0 &&
			c->canvas_wheel_saved_geom.height > 0) {
			c->geom = c->float_geom = c->canvas_wheel_saved_geom;
			c->iscustomsize = 1;
			resize(c, c->geom, (ResizeOpts){.interact = 0});
		}
		c->canvas_wheel_saved = false;
		c->canvas_wheel_released = false;
	}
}

void canvas_wheel_reset(Monitor *m) {
	if (!m)
		return;
	canvas_wheel_restore_clients(m, true);
	m->canvas_wheel_active = false;
	m->canvas_wheel_side = 0;
	m->canvas_wheel_scroll_accum = 0.0;
}

static bool wheel_layout_busy = false;

void canvas_wheel_layout(Monitor *m, bool force_animate) {
	if (!m || !config.canvas_mode || !m->canvas_wheel_active ||
		wheel_layout_busy)
		return;
	wheel_layout_busy = true;

	WheelGroup *groups = NULL;
	int32_t n = canvas_wheel_collect(m, &groups);
	if (n <= 0) {
		canvas_wheel_free_groups(groups, n);
		wheel_layout_busy = false;
		return;
	}

	bool side_changed = false;
	int32_t sel_group = -1;
	if (m->sel) {
		for (int32_t i = 0; i < n && sel_group < 0; i++) {
			for (int32_t j = 0; j < groups[i].count; j++) {
				if (groups[i].clients[j] == m->sel) {
					sel_group = i;
					break;
				}
			}
		}
	}
	if (sel_group >= 0 && sel_group != m->canvas_wheel_side) {
		m->canvas_wheel_side = sel_group;
		side_changed = true;
	}
	if (m->canvas_wheel_side < 0)
		m->canvas_wheel_side = 0;
	if (m->canvas_wheel_side >= n) {
		m->canvas_wheel_side = n - 1;
		side_changed = true;
	}

	double W = m->m.width > 0 ? m->m.width : 1366.0;
	double H = m->m.height > 0 ? m->m.height : 768.0;
	double origin_x = m->m.x + W / 2.0;
	double origin_y = m->m.y + H / 2.0;
	double radius = n > 1 ? fmax(W, H) * 1.15 : 0.0;

	double active_gx = origin_x, active_gy = origin_y;
	/* Minimum size of the monitor is used to keep the spacing sane when a
	 * group has only tiny or huge windows. */
	for (int32_t i = 0; i < n; i++) {
		WheelGroup *g = &groups[i];
		double angle = -M_PI / 2.0 + (2.0 * M_PI * i) / (double)n;
		double gx = origin_x + cos(angle) * radius;
		double gy = origin_y + sin(angle) * radius;
		if (i == m->canvas_wheel_side) {
			active_gx = gx;
			active_gy = gy;
		}

		int32_t k = g->count;
		int32_t cols = (int32_t)ceil(sqrt((double)k));
		if (cols < 1)
			cols = 1;
		int32_t rows = (k + cols - 1) / cols;
		double max_w = 420.0, max_h = 300.0;
		for (int32_t j = 0; j < k; j++) {
			Client *c = g->clients[j];
			if (c->geom.width > max_w)
				max_w = c->geom.width;
			if (c->geom.height > max_h)
				max_h = c->geom.height;
		}
		double step_x = fmin(max_w * 0.62, W * 0.48);
		double step_y = fmin(max_h * 0.62, H * 0.48);

		for (int32_t j = 0; j < k; j++) {
			Client *c = g->clients[j];
			int32_t col = j % cols;
			int32_t row = j / cols;
			double ox = (col - (cols - 1) / 2.0) * step_x;
			double oy = (row - (rows - 1) / 2.0) * step_y;
			int32_t cw = c->geom.width > 0 ? c->geom.width : 800;
			int32_t ch = c->geom.height > 0 ? c->geom.height : 600;
			struct wlr_box geom = {
				.x = (int32_t)llround(gx + ox - cw / 2.0),
				.y = (int32_t)llround(gy + oy - ch / 2.0),
				.width = cw,
				.height = ch,
			};
			c->geom = geom;
			c->float_geom = geom;
			c->iscustomsize = 1;
			resize(c, c->geom, (ResizeOpts){.interact = 0});
		}
	}

	if (force_animate || side_changed) {
		canvas_anim_pan_target(m, active_gx - origin_x,
							   active_gy - origin_y, true);
	}

	canvas_wheel_free_groups(groups, n);
	wheel_layout_busy = false;
}

void canvas_wheel_on_arrange(Monitor *m) {
	if (!m || !config.canvas_mode || !m->canvas_wheel_active)
		return;
	canvas_wheel_layout(m, false);
}

void canvas_wheel_toggle(Monitor *m) {
	if (!m || !config.canvas_mode)
		return;

	if (m->canvas_wheel_active) {
		m->canvas_wheel_active = false;
		m->canvas_wheel_scroll_accum = 0.0;
		canvas_wheel_restore_clients(m, true);
		canvas_wheel_free_groups(NULL, 0);
		canvas_refresh(m);
		request_fresh_all_monitors();
		return;
	}

	/* Enter the wheel: snapshot the free positions and make sure every
	 * visible window is floating so the tiling layout does not fight the
	 * wheel placement. */
	Client *c;
	wl_list_for_each(c, &server.clients, link) {
		if (c->mon != m)
			continue;
		c->canvas_wheel_released = false;
		c->canvas_wheel_saved = false;
	}
	wl_list_for_each(c, &server.clients, link) {
		if (c->mon != m || !client_surface(c) || !client_surface(c)->mapped)
			continue;
		if (client_is_unmanaged(c) || client_is_x11_popup(c) ||
			c->isfullscreen || c->ismaximizescreen || c->isminimized ||
			c->is_in_scratchpad)
			continue;
		if (!VISIBLEON(c, m))
			continue;
		if (!c->isfloating) {
			client_set_floating(c, 1, false);
			c->canvas_auto_free = 1;
		}
		c->canvas_wheel_saved_geom = c->geom;
		c->canvas_wheel_saved = true;
	}
	m->canvas_wheel_side = 0;
	m->canvas_wheel_scroll_accum = 0.0;
	m->canvas_wheel_active = true;
	canvas_wheel_layout(m, true);
	request_fresh_all_monitors();
}

void canvas_wheel_scroll(Monitor *m, int32_t dir) {
	if (!canvas_wheel_is_active(m) || dir == 0)
		return;

	WheelGroup *groups = NULL;
	int32_t n = canvas_wheel_collect(m, &groups);
	if (n <= 0) {
		canvas_wheel_free_groups(groups, n);
		return;
	}
	int32_t cur = m->canvas_wheel_side;
	if (cur < 0 || cur >= n)
		cur = 0;
	int32_t next = ((cur + dir) % n + n) % n;
	m->canvas_wheel_side = next;
	if (groups[next].count > 0) {
		Client *target = groups[next].clients[0];
		if (target)
			client_focus(target, 1);
	}
	canvas_wheel_free_groups(groups, n);
	canvas_wheel_layout(m, true);
}

void canvas_wheel_release(Monitor *m, Client *c) {
	if (!m || !c || !m->canvas_wheel_active)
		return;
	c->canvas_wheel_released = true;
	c->canvas_wheel_saved = false;
	/* Keep the window exactly where it is on the canvas; it just stops
	 * being rearranged by the wheel. */
	c->isfloating = 1;
	c->float_geom = c->geom;
	canvas_wheel_layout(m, false);
	request_fresh_all_monitors();
}
