#include "mango/manage/drag_drop.h"
#include "mango/animation/client.h"
#include "mango/canvas/canvas.h"
#include "mango/common/scene_node.h"
#include "mango/common/server.h"
#include "mango/common/util.h"
#include "mango/input/pointer.h"
#include "mango/input/seat.h"
#include "mango/layout/arrange.h"
#include "mango/layout/dwindle.h"
#include "mango/layout/layout.h"
#include "mango/layout/scroll.h"
#include "mango/manage/client.h"
#include "mango/manage/misc.h"
#include "mango/manage/monitor.h"
#include "mango/workspace_overview/client_effects.h"
#include "mango/workspace_overview/workspace_overview.h"
#include "mango/workspace_overview/workspace_overview_internal.h"
#include <limits.h>
#include <math.h>
#include <scenefx/types/wlr_scene.h>
#include <stdint.h>
#include <stdlib.h>
#include <time.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_subcompositor.h>
#include <wlr/util/box.h>

struct client_drag_card_surface {
	Client *client;
	struct wlr_surface *surface;
	struct wlr_scene_surface *scene_surface;
	int sx;
	int sy;
	struct wl_list link;
	struct wl_listener commit;
	struct wl_listener destroy;
	struct wl_listener frame_done;
};

static void client_drag_card_surface_commit(struct wl_listener *listener,
											void *data) {
	struct client_drag_card_surface *entry =
		wl_container_of(listener, entry, commit);
	if (entry->client && entry->client->drag_card_tree)
		client_drag_card_layout(entry->client);
}

static void client_drag_card_surface_destroy(struct wl_listener *listener,
											 void *data) {
	struct client_drag_card_surface *entry =
		wl_container_of(listener, entry, destroy);
	wl_list_remove(&entry->commit.link);
	wl_list_remove(&entry->frame_done.link);
	wl_list_remove(&entry->destroy.link);
	wl_list_remove(&entry->link);
	free(entry);
}

static void client_drag_card_surface_frame_done(struct wl_listener *listener,
												void *data) {
	struct client_drag_card_surface *entry =
		wl_container_of(listener, entry, frame_done);
	struct wlr_scene_frame_done_event *event = data;
	if (entry->scene_surface && entry->scene_surface->buffer &&
		entry->scene_surface->buffer->primary_output == event->output) {
		wlr_surface_send_frame_done(entry->surface, &event->when);
	}
}

static void client_drag_card_surface_add(struct wlr_surface *surface, int sx,
										 int sy, void *data) {
	Client *c = data;
	if (!c || !c->drag_card_tree || !surface)
		return;

	struct client_drag_card_surface *entry = calloc(1, sizeof(*entry));
	if (!entry)
		return;
	entry->client = c;
	entry->surface = surface;
	entry->sx = sx;
	entry->sy = sy;
	entry->destroy.notify = client_drag_card_surface_destroy;
	wl_signal_add(&surface->events.destroy, &entry->destroy);
	entry->scene_surface = wlr_scene_surface_create(c->drag_card_tree, surface);
	if (!entry->scene_surface) {
		wl_list_remove(&entry->destroy.link);
		free(entry);
		return;
	}

	wlr_scene_buffer_set_filter_mode(entry->scene_surface->buffer,
									 WLR_SCALE_FILTER_BILINEAR);
	entry->commit.notify = client_drag_card_surface_commit;
	wl_signal_add(&surface->events.commit, &entry->commit);
	entry->frame_done.notify = client_drag_card_surface_frame_done;
	wl_signal_add(&entry->scene_surface->buffer->events.frame_done,
				  &entry->frame_done);
	wl_list_insert(&c->drag_card_surfaces, &entry->link);
}

static void client_drag_card_attach_group_bars(Client *c) {
	if (!c || !c->drag_card_tree)
		return;

	for (Client *cur = client_group_head(c); cur; cur = cur->group_next) {
		if (!cur->group_bar)
			continue;
		struct wlr_scene_node *node = &cur->group_bar->scene->node;
		if (node->parent != c->drag_card_tree)
			wlr_scene_node_reparent(node, c->drag_card_tree);
	}
}

static void client_drag_card_restore_group_bars(Client *c) {
	if (!c || !c->drag_card_tree)
		return;

	struct wlr_scene_tree *drag_tree = c->drag_card_tree;
	struct wlr_scene_node *node, *tmp;
	wl_list_for_each_safe(node, tmp, &drag_tree->children, link) {
		MangoSceneNode *data = node->data;
		if (!data || data->type != GroupBar)
			continue;

		MangoBarDecoration *bar = data->owner;
		Client *owner = bar ? bar->node_data : NULL;
		int32_t x = node->x;
		int32_t y = node->y;
		struct wlr_scene_tree *parent = server.layers[LyrOverlay];
		if (owner && owner->mon)
			parent = server.layers[client_target_layer(owner)];

		wlr_scene_node_reparent(node, parent);
		wlr_scene_node_set_position(node, drag_tree->node.x + x,
									drag_tree->node.y + y);
	}
}

static void client_drag_card_destroy_nodes(Client *c) {
	if (!c)
		return;

	client_drag_card_restore_group_bars(c);
	struct client_drag_card_surface *entry, *tmp;
	wl_list_for_each_safe(entry, tmp, &c->drag_card_surfaces, link) {
		wl_list_remove(&entry->commit.link);
		wl_list_remove(&entry->frame_done.link);
		wl_list_remove(&entry->destroy.link);
		wl_list_remove(&entry->link);
		free(entry);
	}
	wsov_live_effects_destroy(c->drag_card_effects);
	c->drag_card_effects = NULL;
	if (c->drag_card_tree)
		wlr_scene_node_destroy(&c->drag_card_tree->node);
	c->drag_card_tree = NULL;
	c->drag_card_shield = NULL;
	c->need_output_flush = false;
}

static void client_drag_begin_floating(Client *c) {
	c->drag_to_tile = true;
	exit_scroller_stack(c);
	client_set_floating(c, 1, false);
	c->drag_tile_float_backup_geom = c->float_geom;
	c->old_stack_inner_per = 0.0f;
	c->old_master_inner_per = 0.0f;
	set_size_per(c->mon, c, false);
}

bool client_drag_begin(Client *c, double x, double y) {
	if (!c || !c->mon)
		return false;

	if (!c->isfloating)
		client_drag_begin_floating(c);

	/*
	 * Build the card from the current buffer aspect without resizing the
	 * client. The live scene is scaled for the drag; the real window only
	 * receives a configure when it is placed after release.
	 *
	 * The card tree lives in screen space (a normal overlay layer), so all of
	 * its geometry must be in screen coordinates even when the client sits on
	 * a panned/zoomed canvas.
	 */
	struct wlr_box screen_geometry = c->geom;
	double screen_x = x, screen_y = y;
	bool on_canvas = canvas_client_is_on_canvas(c);
	if (on_canvas) {
		double x0, y0, x1, y1;
		canvas_canvas_to_screen(c->mon, c->geom.x, c->geom.y, &x0, &y0);
		canvas_canvas_to_screen(c->mon, c->geom.x + c->geom.width,
								c->geom.y + c->geom.height, &x1, &y1);
		screen_geometry = (struct wlr_box){
			.x = (int32_t)lround(x0),
			.y = (int32_t)lround(y0),
			.width = MANGO_MAX(1, (int32_t)lround(x1 - x0)),
			.height = MANGO_MAX(1, (int32_t)lround(y1 - y0)),
		};
		canvas_canvas_to_screen(c->mon, x, y, &screen_x, &screen_y);
	}

	struct wlr_box card_geometry = screen_geometry;
	if (c->drag_to_tile && config.drag_tile_to_tile) {
		int32_t source_width = MANGO_MAX(1, card_geometry.width);
		int32_t source_height = MANGO_MAX(1, card_geometry.height);
		int32_t max_width = MANGO_MAX(1, c->mon->m.width / 2);
		int32_t max_height = MANGO_MAX(1, c->mon->m.height / 2);
		double card_scale = 1.0;
		if (source_width > max_width)
			card_scale =
				MANGO_MIN(card_scale, (double)max_width / source_width);
		if (source_height > max_height)
			card_scale =
				MANGO_MIN(card_scale, (double)max_height / source_height);
		int32_t card_width =
			MANGO_MAX(1, (int32_t)lround(source_width * card_scale));
		int32_t card_height =
			MANGO_MAX(1, (int32_t)lround(source_height * card_scale));
		card_geometry = (struct wlr_box){
			.x = (int32_t)lround(screen_x) - card_width / 2,
			.y = (int32_t)lround(screen_y) - card_height / 2,
			.width = card_width,
			.height = card_height,
		};
	}
	if (!client_drag_card_begin(c, &card_geometry))
		card_geometry = screen_geometry;
	/* The card is scaled against the canvas-space geometry; using the
	 * already zoomed screen box here would cancel the zoom and make the
	 * dragged window suddenly change size (larger text when zoomed out). */
	c->drag_card_source_geom = c->geom;

	c->drag_card_offset_x = screen_x - card_geometry.x;
	c->drag_card_offset_y = screen_y - card_geometry.y;

	/* Fallback geometry (no card): the real window is moved in canvas
	 * coordinates. */
	server.grab_offset_x = (int32_t)(x - c->geom.x);
	server.grab_offset_y = (int32_t)(y - c->geom.y);
	return true;
}

void client_drag_card_layout(Client *c) {
	if (!c || !c->drag_card_tree)
		return;

	struct wlr_box card = c->drag_card_geom;
	struct wlr_box source = c->drag_card_source_geom;
	if (card.width <= 0 || card.height <= 0 || source.width <= 0 ||
		source.height <= 0)
		return;

	c->animation.current = card;
	wlr_scene_node_set_position(&c->drag_card_tree->node, card.x, card.y);
	client_draw_group_bar(c, (struct ivec2){0});
	wlr_scene_node_raise_to_top(&c->drag_card_tree->node);

	double scale_x = (double)card.width / source.width;
	double scale_y = (double)card.height / source.height;
	double effect_scale = fmin(scale_x, scale_y);
	int32_t border_x = (int32_t)lround(c->bw * scale_x);
	int32_t border_y = (int32_t)lround(c->bw * scale_y);
	struct wlr_box content = {
		.x = border_x,
		.y = border_y,
		.width = MANGO_MAX(1, card.width - 2 * border_x),
		.height = MANGO_MAX(1, card.height - 2 * border_y),
	};

	struct wlr_box geometry = {0};
	client_get_geometry(c, &geometry);
	double natural_w;
	double natural_h;
	double natural_x;
	double natural_y;
#ifdef XWAYLAND
	if (client_is_x11(c)) {
		struct wlr_surface *surface = client_surface(c);
		natural_w = surface ? surface->current.width : 0;
		natural_h = surface ? surface->current.height : 0;
		natural_x = 0;
		natural_y = 0;
	} else
#endif
	{
		natural_w = geometry.width;
		natural_h = geometry.height;
		natural_x = geometry.x;
		natural_y = geometry.y;
	}
	if (natural_w <= 0 || natural_h <= 0) {
		struct client_drag_card_surface *entry;
		wl_list_for_each(entry, &c->drag_card_surfaces, link) {
			wlr_scene_node_set_enabled(&entry->scene_surface->buffer->node,
									   false);
		}
		return;
	}

	struct wlr_box window_box = {0, 0, card.width, card.height};
	struct wlr_box visible_clip = {
		.x = server.scene_geometry.x - card.x,
		.y = server.scene_geometry.y - card.y,
		.width = server.scene_geometry.width,
		.height = server.scene_geometry.height,
	};
	wsov_live_effects_update(c->drag_card_effects, &window_box, &visible_clip,
							 effect_scale);

	struct client_drag_card_surface *entry;
	wl_list_for_each(entry, &c->drag_card_surfaces, link) {
		struct wlr_scene_buffer *buffer = entry->scene_surface->buffer;
		int32_t surface_w = entry->surface->current.width;
		int32_t surface_h = entry->surface->current.height;
		if (surface_w <= 0 || surface_h <= 0) {
			wlr_scene_node_set_enabled(&buffer->node, false);
			continue;
		}

		struct wlr_box dest = {
			.x = content.x + (int32_t)floor((entry->sx - natural_x) * scale_x),
			.y = content.y + (int32_t)floor((entry->sy - natural_y) * scale_y),
			.width = MANGO_MAX(1, (int32_t)ceil(surface_w * scale_x)),
			.height = MANGO_MAX(1, (int32_t)ceil(surface_h * scale_y)),
		};
		struct wlr_box card_visible;
		struct wlr_box visible;
		if (!wlr_box_intersection(&card_visible, &dest, &content) ||
			card_visible.width <= 0 || card_visible.height <= 0) {
			wlr_scene_node_set_enabled(&buffer->node, false);
			continue;
		}
		visible = card_visible;

		struct wlr_fbox surface_box = {
			.x = (visible.x - dest.x) / scale_x,
			.y = (visible.y - dest.y) / scale_y,
			.width = visible.width / scale_x,
			.height = visible.height / scale_y,
		};
		struct wlr_fbox source;
		client_surface_get_source_box(entry->surface, &surface_box, &source);
		if (!client_buffer_clamp_source_box(buffer, &source)) {
			wlr_scene_node_set_enabled(&buffer->node, false);
			continue;
		}

		wlr_scene_node_set_enabled(&buffer->node, true);
		wlr_scene_node_set_position(&buffer->node, visible.x, visible.y);
		wlr_scene_buffer_set_dest_size(buffer, visible.width, visible.height);
		wlr_scene_buffer_set_source_box(buffer, &source);
		wsov_live_effects_apply_surface(c->drag_card_effects, buffer,
										effect_scale);
		wlr_scene_buffer_set_opacity(
			buffer,
			CLAMP_FLOAT(c->opacity_animation.current_opacity, 0.0, 1.0));
	}

	if (server.active_capture_count > 0 && c->shield_when_capture) {
		wlr_scene_node_set_position(&c->drag_card_shield->node, 0, 0);
		wlr_scene_rect_set_size(c->drag_card_shield, card.width, card.height);
		wlr_scene_node_raise_to_top(&c->drag_card_shield->node);
		wlr_scene_node_set_enabled(&c->drag_card_shield->node, true);
	} else if (c->drag_card_shield->node.enabled) {
		wlr_scene_node_lower_to_bottom(&c->drag_card_shield->node);
		wlr_scene_node_set_enabled(&c->drag_card_shield->node, false);
	}
}

bool client_drag_card_active(const Client *c) { return c && c->drag_card_tree; }

bool client_drag_card_begin(Client *c, const struct wlr_box *geometry) {
	if (!c || !geometry || c->drag_card_tree || !client_surface(c) ||
		!client_surface(c)->mapped) {
		return false;
	}

	if (!server.layers[LyrSpecialOverlay]) {
		return false;
	}

	struct wlr_scene_tree *tree =
		wlr_scene_tree_create(server.layers[LyrSpecialOverlay]);
	if (!tree)
		return false;
	MangoSceneNode *node_data = mango_scene_node_set(&tree->node, c->type, c);
	if (!node_data) {
		wlr_scene_node_destroy(&tree->node);
		return false;
	}
	/* The pointer grab owns input; the visual card must not shadow drop
	 * targets. */
	node_data->ignore_hit = true;
	c->drag_card_tree = tree;
	c->drag_card_source_geom = c->geom;
	c->drag_card_geom = *geometry;
	c->drag_target_x = c->drag_pos_x = geometry->x;
	c->drag_target_y = c->drag_pos_y = geometry->y;
	c->drag_inertia_vx = 0.0;
	c->drag_inertia_vy = 0.0;
	c->drag_inertia_active = false;
	c->drag_last_tick_ms = 0;
	c->drag_last_pointer_ms = 0;
	wl_list_init(&c->drag_card_surfaces);

	c->drag_card_effects = wsov_live_effects_create(tree, c);

	wlr_surface_for_each_surface(client_surface(c),
								 client_drag_card_surface_add, c);
	if (wl_list_empty(&c->drag_card_surfaces)) {
		client_drag_card_destroy_nodes(c);
		return false;
	}

	c->drag_card_shield =
		wlr_scene_rect_create(tree, 0, 0, (float[4]){0, 0, 0, 0xff});
	if (!c->drag_card_shield) {
		client_drag_card_destroy_nodes(c);
		return false;
	}
	wlr_scene_node_set_enabled(&c->drag_card_shield->node, false);

	client_drag_card_attach_group_bars(c);
	client_drag_card_update(c, geometry);
	if (c->tab_bar)
		wlr_scene_node_set_enabled(&c->tab_bar->scene->node, false);
	client_update_visibility(c);
	request_fresh_all_monitors();
	return true;
}

void client_drag_card_update(Client *c, const struct wlr_box *geometry) {
	if (!c || !geometry || !c->drag_card_tree)
		return;

	c->drag_card_geom = *geometry;
	c->need_output_flush = false;
	client_drag_card_layout(c);
	request_fresh_all_monitors();
}

static uint64_t drag_now_ms(void) {
	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	return (uint64_t)now.tv_sec * 1000 + (uint64_t)now.tv_nsec / 1000000;
}

static void drag_card_set_position(Client *c, double x, double y) {
	if (!c || !c->drag_card_tree)
		return;
	c->drag_pos_x = x;
	c->drag_pos_y = y;

	struct wlr_box geometry = c->drag_card_geom;
	geometry.x = (int32_t)lround(x);
	geometry.y = (int32_t)lround(y);
	if (geometry.x == c->drag_card_geom.x &&
		geometry.y == c->drag_card_geom.y)
		return;
	client_drag_card_update(c, &geometry);
}

bool client_drag_inertia_start(Client *c) {
	if (!c || !c->drag_card_tree)
		return false;

	uint64_t release_now = drag_now_ms();
	/* Only glide if the window was still being dragged when released. A
	 * pause before letting go means the user placed it intentionally. */
	bool moving_at_release = c->drag_last_pointer_ms &&
							 release_now - c->drag_last_pointer_ms <= 100;
	double speed = hypot(c->drag_inertia_vx, c->drag_inertia_vy);
	if (!moving_at_release) {
		c->drag_inertia_vx = c->drag_inertia_vy = 0.0;
		speed = 0.0;
	}
	/* Very fast flicks would fly across the whole canvas: cap the launch
	 * speed while keeping the direction. */
	const double max_speed = 3600.0;
	if (speed > max_speed) {
		double scale = max_speed / speed;
		c->drag_inertia_vx *= scale;
		c->drag_inertia_vy *= scale;
		speed = max_speed;
	}
	/* Below this the window just settles where the pointer left it. */
	if (speed < 90.0) {
		drag_card_set_position(c, c->drag_target_x, c->drag_target_y);
		c->drag_inertia_vx = c->drag_inertia_vy = 0.0;
		return false;
	}

	uint64_t now = drag_now_ms();
	c->drag_inertia_active = true;
	c->drag_inertia_start_ms = now;
	c->drag_last_tick_ms = now;
	request_fresh_all_monitors();
	return true;
}

/* A new click cancels any card still gliding, landing it where it is now
 * instead of letting the old drop steal focus from the new interaction. */
void client_drag_inertia_stop_all(void) {
	Client *c, *tmp;
	bool stopped = false;
	wl_list_for_each_safe(c, tmp, &server.clients, link) {
		if (!c->drag_inertia_active)
			continue;
		c->drag_inertia_active = false;
		c->drag_inertia_vx = 0.0;
		c->drag_inertia_vy = 0.0;
		if (c->drag_card_tree)
			client_drag_card_finish(c);
		stopped = true;
	}
	if (stopped)
		mango_heap_trim();
	request_fresh_all_monitors();
}

/* Per-frame update for the drag card: lagging follow while grabbed and the
 * inertial slide after release. Returns true while another frame is needed. */
bool client_drag_tick(void) {
	bool active = false;
	uint64_t now = drag_now_ms();
	Client *c, *tmp;

	wl_list_for_each_safe(c, tmp, &server.clients, link) {
		if (c->drag_inertia_active) {
			if (!c->drag_card_tree || c->iskilling) {
				c->drag_inertia_active = false;
				continue;
			}
			double dt = c->drag_last_tick_ms
							? (double)(now - c->drag_last_tick_ms) / 1000.0
							: 1.0 / 120.0;
			c->drag_last_tick_ms = now;
			if (dt <= 0.0) {
				active = true;
				continue;
			}
			if (dt > 0.05)
				dt = 0.05;

			double speed = hypot(c->drag_inertia_vx, c->drag_inertia_vy);
			uint64_t elapsed = c->drag_inertia_start_ms
								   ? now - c->drag_inertia_start_ms
								   : 0;
			if (speed < 30.0 || elapsed > 2600) {
				c->drag_inertia_active = false;
				c->drag_inertia_vx = c->drag_inertia_vy = 0.0;
				struct wlr_box card = c->drag_card_geom;
				Monitor *target = monitor_at_point(
					card.x + card.width / 2.0, card.y + card.height / 2.0);
				client_drag_card_finish(c);
				pointer_finish_released_move(c, target);
				mango_heap_trim();
				active = true;
				continue;
			}

			double nx = c->drag_pos_x + c->drag_inertia_vx * dt;
			double ny = c->drag_pos_y + c->drag_inertia_vy * dt;
			/* Wet-ice-like deceleration: long smooth glide, no hard stop. */
			double damping = exp(-3.0 * dt);
			c->drag_inertia_vx *= damping;
			c->drag_inertia_vy *= damping;
			drag_card_set_position(c, nx, ny);
			active = true;
			continue;
		}

		if (server.cursor_mode != CurMove || server.grab_client != c ||
			!c->drag_card_tree)
			continue;

		double dt = c->drag_last_tick_ms
						? (double)(now - c->drag_last_tick_ms) / 1000.0
						: 1.0 / 120.0;
		c->drag_last_tick_ms = now;
		if (dt <= 0.0) {
			active = true;
			continue;
		}
		if (dt > 0.05)
			dt = 0.05;

		double old_x = c->drag_pos_x;
		double old_y = c->drag_pos_y;
		double dx = c->drag_target_x - old_x;
		double dy = c->drag_target_y - old_y;
		/* Slight elastic lag behind the cursor (about 28 ms). */
		double alpha = 1.0 - exp(-dt / 0.028);
		double nx = old_x + dx * alpha;
		double ny = old_y + dy * alpha;
		if (fabs(c->drag_target_x - nx) < 0.35)
			nx = c->drag_target_x;
		if (fabs(c->drag_target_y - ny) < 0.35)
			ny = c->drag_target_y;

		double inst_vx = (nx - old_x) / dt;
		double inst_vy = (ny - old_y) / dt;
		bool moving = nx != old_x || ny != old_y;
		if (moving) {
			c->drag_inertia_vx =
				c->drag_inertia_vx * 0.35 + inst_vx * 0.65;
			c->drag_inertia_vy =
				c->drag_inertia_vy * 0.35 + inst_vy * 0.65;
			drag_card_set_position(c, nx, ny);
			active = true;
		} else {
			/* Settled under a stationary pointer: no inertia to launch. */
			c->drag_inertia_vx = 0.0;
			c->drag_inertia_vy = 0.0;
		}
		if (c->drag_last_pointer_ms &&
			now - c->drag_last_pointer_ms > 100) {
			c->drag_inertia_vx = 0.0;
			c->drag_inertia_vy = 0.0;
		}
	}
	return active;
}

bool client_drag_card_finish(Client *c) {
	if (!c || !c->drag_card_tree)
		return false;

	struct wlr_box final_geometry = c->drag_card_geom;
	/* The card is in screen space; the client lives in canvas space. */
	if (c->mon && canvas_client_is_on_canvas(c)) {
		double x0, y0, x1, y1;
		canvas_screen_to_canvas(c->mon, final_geometry.x, final_geometry.y,
							   &x0, &y0);
		canvas_screen_to_canvas(
			c->mon, final_geometry.x + final_geometry.width,
			final_geometry.y + final_geometry.height, &x1, &y1);
		final_geometry = (struct wlr_box){
			.x = (int32_t)lround(x0),
			.y = (int32_t)lround(y0),
			.width = MANGO_MAX(1, (int32_t)lround(x1 - x0)),
			.height = MANGO_MAX(1, (int32_t)lround(y1 - y0)),
		};
	}
	client_drag_card_destroy_nodes(c);
	c->geom = c->float_geom = c->current = c->pending = c->animainit_geom =
		c->animation.current = c->animation.initial = final_geometry;
	c->drag_card_geom = final_geometry;
	c->animation.running = false;
	c->animation.should_animate = false;
	c->animation.tagining = false;
	c->animation.tagouting = false;
	wlr_scene_node_set_position(&c->scene->node, final_geometry.x,
								final_geometry.y);
	client_update_visibility(c);
	client_set_finish_geometry(c);
	request_fresh_all_monitors();
	return true;
}

void client_drag_card_cancel(Client *c) {
	if (!c)
		return;

	c->drag_inertia_active = false;
	c->drag_inertia_vx = 0.0;
	c->drag_inertia_vy = 0.0;
	if (!c->drag_card_tree)
		return;

	client_drag_card_destroy_nodes(c);
	if (c->scene)
		client_update_visibility(c);
	request_fresh_all_monitors();
}

static Client *client_drag_group_bar_target_at(double x, double y,
											   Client *ignore) {
	/* Borrow the transparency flag so the dragged window cannot swallow the
	 * hit test aimed at the bar underneath it. */
	bool scene_hit = false, bar_hit = false;

	if (ignore) {
		scene_hit = mango_scene_node_get_ignore_hit(&ignore->scene->node);
		mango_scene_node_set_ignore_hit(&ignore->scene->node, true);
		if (ignore->group_bar) {
			bar_hit = mango_scene_node_get_ignore_hit(
				&ignore->group_bar->scene->node);
			mango_scene_node_set_ignore_hit(&ignore->group_bar->scene->node,
											true);
		}
	}

	MangoBarDecoration *bar = NULL;
	node_at_point(x, y, NULL, NULL, NULL, &bar, NULL, NULL);

	if (ignore) {
		mango_scene_node_set_ignore_hit(&ignore->scene->node, scene_hit);
		if (ignore->group_bar)
			mango_scene_node_set_ignore_hit(&ignore->group_bar->scene->node,
											bar_hit);
	}

	Client *owner = (bar && bar->node_data) ? (Client *)bar->node_data : NULL;
	Client *target = client_group_active(owner);
	return target != ignore ? target : NULL;
}

void client_drag_update_wsov_drop_area(Client *c, double x, double y) {
	Client *target = NULL;
	Client *drop_target = NULL;

	if (c && c->drag_to_tile) {
		target = client_drag_group_bar_target_at(x, y, c);
		if (config.drag_tile_to_tile)
			drop_target = target ? target : client_drag_find_closest_tiled(c);
		else
			drop_target = target;
	}
	server.drop_to_group = target != NULL;

	if (drop_target == server.drop_client) {
		if (drop_target) {
			drop_target->enable_drop_area_draw = true;
			client_set_drop_area(drop_target);
		}
		return;
	}
	if (server.drop_client) {
		server.drop_client->enable_drop_area_draw = false;
		client_set_drop_area(server.drop_client);
	}
	server.drop_client = drop_target;
	if (server.drop_client) {
		server.drop_client->enable_drop_area_draw = true;
		client_set_drop_area(server.drop_client);
	}
}

void client_drag_motion(Client *c, double x, double y, bool wsov_drop_target) {
	if (!c || server.cursor_mode != CurMove)
		return;

	/* The card and the hit tests below are in screen space, the client
	 * geometry is in canvas space. */
	double screen_x = x, screen_y = y;
	if (canvas_client_is_on_canvas(c))
		canvas_canvas_to_screen(c->mon, x, y, &screen_x, &screen_y);

	c->iscustomsize = 1;
	Client *target = NULL;
	if (c->drag_to_tile && !wsov_drop_target)
		target = client_drag_group_bar_target_at(screen_x, screen_y, c);
	server.drop_to_group = target != NULL;

	Client *closest = NULL;
	if (!wsov_drop_target) {
		if (config.drag_tile_to_tile && c->drag_to_tile)
			closest = target ? target : client_drag_find_closest_tiled(c);
		else
			closest = target;
	}

	if (c->drag_card_tree)
		workspace_overview_handle_normal_drag_motion(screen_x, screen_y);

	if (!wsov_drop_target && closest && server.drop_client &&
		closest != server.drop_client) {
		server.drop_client->enable_drop_area_draw = false;
		client_set_drop_area(server.drop_client);
		server.drop_client = closest;
		server.drop_client->enable_drop_area_draw = true;
		client_set_drop_area(server.drop_client);
	} else if (!wsov_drop_target && closest) {
		server.drop_client = closest;
		server.drop_client->enable_drop_area_draw = true;
		client_set_drop_area(server.drop_client);
	} else if (!wsov_drop_target && server.drop_client) {
		server.drop_client->enable_drop_area_draw = false;
		client_set_drop_area(server.drop_client);
		server.drop_client = NULL;
	}

	if (client_drag_card_active(c)) {
		/* The card follows the pointer with a tiny lag instead of being
		 * glued to it; the frame tick integrates the motion and gathers
		 * velocity for the inertial glide after release. */
		double ntx = (double)screen_x - c->drag_card_offset_x;
		double nty = (double)screen_y - c->drag_card_offset_y;
		if (ntx != c->drag_target_x || nty != c->drag_target_y) {
			c->drag_target_x = ntx;
			c->drag_target_y = nty;
			c->drag_last_pointer_ms = drag_now_ms();
		}
		request_fresh_all_monitors();
	} else {
		c->float_geom = (struct wlr_box){
			.x = (int32_t)round(x) - server.grab_offset_x,
			.y = (int32_t)round(y) - server.grab_offset_y,
			.width = c->geom.width,
			.height = c->geom.height,
		};
		resize(c, c->float_geom, (ResizeOpts){.interact = 1});
	}
}

void client_drag_motion_wsov(double x, double y) {
	double dx = x - wsov.drag_start_x;
	double dy = y - wsov.drag_start_y;
	int32_t drag_threshold = config.workspace_overview_drag_threshold;
	if (!wsov.moved && dx * dx + dy * dy >= drag_threshold * drag_threshold) {
		if (!server.cursor_hidden)
			wlr_cursor_set_xcursor(server.cursor, server.cursor_manager,
								   "grabbing");
		if (wsov.has_drag_client) {
			struct wsov_cell *source = wsov_cell_for_tag(wsov.source_tag);
			bool started = false;
			Client *drag_client = wsov.drag_client;
			wsov_begin_drag_floating(drag_client);
			source = wsov_cell_for_tag(wsov.source_tag);
			if (source) {
				struct wsov_item *item = NULL;
				for (int i = 0; i < source->item_count; i++) {
					if (source->items[i].client == drag_client) {
						item = &source->items[i];
						break;
					}
				}
				if (item)
					started = wsov_begin_drag_live(item, x, y);
			}
			if (started) {
				uint32_t tags = wsov_client_tags(drag_client) |
								wsov_tag_bit(wsov.source_tag);
				wsov_refresh_workspace_tags(tags);
			} else {
				wsov_restore_drag_floating();
				if (wsov.mon)
					arrange(wsov.mon, false, false);
				wsov.moved = false;
			}
		} else {
			wsov.moved = true;
		}
	}

	if (!wsov.moved)
		return;

	bool cross_drag = false;
	struct wsov_state *drag_scroll_target = NULL;
	if (wsov.has_drag_client && wsov.drag_tree) {
		Monitor *drop_monitor = monitor_at_point(x, y);
		struct wsov_state *drop_state =
			drop_monitor ? drop_monitor->workspace_overview : NULL;
		bool target_normal = drop_monitor && drop_monitor != wsov.mon &&
							 !workspace_overview_is_active_on(drop_monitor);
		bool target_active = drop_state && drop_state != wsov_current &&
							 workspace_overview_is_active_on(drop_monitor);
		bool on_target_root = wsov.drag_tree->node.parent != wsov.root;
		if (target_normal) {
			cross_drag = wsov_position_drag_on_scene(x, y);
			client_drag_update_wsov_drop_area(wsov.drag_client, x, y);
		} else if (target_active || on_target_root) {
			client_drag_update_wsov_drop_area(NULL, x, y);
			cross_drag = wsov_position_drag(x, y);
			if (target_active)
				drag_scroll_target = drop_state;
		} else {
			client_drag_update_wsov_drop_area(NULL, x, y);
			wsov.drag_preview_x =
				(int)lround(x - wsov.mon->m.x) - wsov.drag_grab_x;
			wsov.drag_preview_y =
				(int)lround(y - wsov.mon->m.y) - wsov.drag_grab_y;
			wsov_layout_live_projection();
		}
	}
	/* Stop the source owner even when the drag has crossed into normal mode. */
	wsov_update_drag_scroll(wsov.drag_client, x, y);
	if (drag_scroll_target)
		wsov_update_drag_scroll_on(drag_scroll_target, wsov.drag_client, x, y);
	wsov_clear_drag_scroll_except(drag_scroll_target);
	if (!cross_drag)
		wsov_update_drop_indicator(x, y);
	if (!cross_drag && wsov.has_drag_client && wsov.drag_tree)
		wsov_layout_live_projection();
	wlr_output_schedule_frame(wsov.mon->wlr_output);
}

bool client_drag_finish_on_group(Client *c, double x, double y) {
	if (!c || server.cursor_mode != CurMove || !c->drag_to_tile)
		return false;

	Client *target = client_drag_group_bar_target_at(x, y, c);
	if (!target)
		return false;

	client_drag_card_finish(c);
	server.grab_client = NULL;
	server.grab_button = 0;
	server.cursor_mode = CurNormal;
	server.start_drag_window = false;
	c->drag_to_tile = false;
	if (server.drop_client) {
		server.drop_client->enable_drop_area_draw = false;
		client_set_drop_area(server.drop_client);
		server.drop_client = NULL;
	}
	client_group_join(c, target);
	mango_seat_pointer_clear_focus(server.seat);
	return true;
}

void client_drag_cancel_wsov_handoff(Client *c) {
	if (!c || server.grab_client != c)
		return;

	if (server.cursor_mode == CurMove)
		client_drag_card_finish(c);
	server.cursor_mode = CurNormal;
	server.grab_client = NULL;
	server.grab_button = 0;
	server.grab_is_border_resize = false;
	server.start_drag_window = false;
	server.drop_to_group = false;
	server.group_bar_drag_pending = false;
	server.group_bar_drag_client = NULL;
	if (server.drop_client) {
		server.drop_client->enable_drop_area_draw = false;
		client_set_drop_area(server.drop_client);
		server.drop_client = NULL;
	}
	mango_seat_pointer_clear_focus(server.seat);
}

Client *client_drag_find_closest_tiled(Client *c) {
	Client *tc, *closest = NULL;
	long min_dist = LONG_MAX;
	Monitor *cursor_mon = monitor_at_point(server.cursor->x, server.cursor->y);
	/* Client geometry lives in canvas coordinates while the cursor is in
	 * screen coordinates. Convert before the hit test and the distance
	 * math, otherwise both are wrong whenever the camera is panned/zoomed. */
	double px = server.cursor->x, py = server.cursor->y;
	if (c && c->mon && canvas_client_is_on_canvas(c))
		canvas_screen_to_canvas(c->mon, px, py, &px, &py);

	wl_list_for_each(tc, &server.clients, link) {
		if (tc == c || !ISTILED(tc) || !VISIBLEON(tc, cursor_mon))
			continue;

		if (px >= tc->geom.x && px < tc->geom.x + tc->geom.width &&
			py >= tc->geom.y && py < tc->geom.y + tc->geom.height)
			return tc;

		int32_t dx = tc->geom.x + (int32_t)(tc->geom.width / 2) - (int32_t)px;
		int32_t dy = tc->geom.y + (int32_t)(tc->geom.height / 2) - (int32_t)py;
		long dist = (long)dx * dx + (long)dy * dy;
		if (dist < min_dist) {
			min_dist = dist;
			closest = tc;
		}
	}
	return closest;
}

void client_drag_place_tile_on(Client *c, Client *closest) {
	if (closest && closest->mon) {
		const Layout *layout =
			closest->mon->pertag->ltidxs[get_client_tag_idx(closest)];

		if (closest->drop_direction == UNDIR) {
			client_set_floating(c, 0, false);
			wl_list_safe_reinsert_prev(&closest->link, &c->link);
			arrange(closest->mon, false, false);
			return;
		}
		if (layout->id == SCROLLER) {
			scroller_drop_tile(c, closest, 0);
			return;
		}
		if (layout->id == VERTICAL_SCROLLER) {
			scroller_drop_tile(c, closest, 1);
			return;
		}
		if (layout->id == DWINDLE) {
			uint32_t tag = get_client_tag_idx(c);
			bool insert_before = (closest->drop_direction == LEFT ||
								  closest->drop_direction == UP);
			bool split_h = (closest->drop_direction == LEFT ||
							closest->drop_direction == RIGHT);
			dwindle_insert(&c->mon->pertag->dwindle_root[tag], c, closest,
						   config.dwindle_split_ratio, insert_before, split_h,
						   !config.dwindle_drop_simple_split);
			client_set_floating(c, 0, false);
			return;
		}
		if (layout->id == RIGHT_TILE) {
			if (closest->drop_direction == LEFT) {
				wl_list_safe_reinsert_next(&closest->link, &c->link);
			} else if (closest->drop_direction == RIGHT) {
				wl_list_safe_reinsert_prev(&closest->link, &c->link);
			} else if (closest->drop_direction == UP) {
				wl_list_safe_reinsert_prev(&closest->link, &c->link);
			} else {
				wl_list_safe_reinsert_next(&closest->link, &c->link);
			}
			client_set_floating(c, 0, false);
			return;
		}
		if (closest->drop_direction == LEFT || closest->drop_direction == UP)
			wl_list_safe_reinsert_prev(&closest->link, &c->link);
		else
			wl_list_safe_reinsert_next(&closest->link, &c->link);
	}
	client_set_floating(c, 0, false);
}

void client_drag_place_tile(Client *c) {
	client_drag_place_tile_on(c, client_drag_find_closest_tiled(c));
}
