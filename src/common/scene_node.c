#include "mango/common/scene_node.h"
#include "mango/config/parse.h"
#include <limits.h>
#include <math.h>
#include <scenefx/types/wlr_scene.h>
#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/util/addon.h>
#include <wlr/util/box.h>
#include <wlr/util/transform.h>

static void handle_scene_node_destroy(struct wl_listener *listener,
									  void *data) {
	MangoSceneNode *node = wl_container_of(listener, node, destroy);
	wl_list_remove(&node->destroy.link);
	free(node);
}

MangoSceneNode *mango_scene_node_set(struct wlr_scene_node *node, uint32_t type,
									 void *owner) {
	if (!node)
		return NULL;

	/*
	 * A node owns at most one payload. Drop an existing one so a repeated
	 * call cannot leave a stale listener behind.
	 */
	MangoSceneNode *old = node->data;
	if (old) {
		wl_list_remove(&old->destroy.link);
		free(old);
	}

	MangoSceneNode *data = calloc(1, sizeof(*data));
	if (!data)
		return NULL;

	data->type = type;
	data->owner = owner;
	data->destroy.notify = handle_scene_node_destroy;
	wl_signal_add(&node->events.destroy, &data->destroy);
	node->data = data;
	return data;
}

MangoSceneNode *mango_scene_node_find(struct wlr_scene_node *node) {
	for (; node; node = node->parent ? &node->parent->node : NULL) {
		if (node->data) {
			return node->data;
		}
	}
	return NULL;
}

void mango_scene_node_set_ignore_hit(struct wlr_scene_node *node,
									 bool ignore_hit) {
	if (!node || !node->data) {
		return;
	}
	((MangoSceneNode *)node->data)->ignore_hit = ignore_hit;
}

bool mango_scene_node_get_ignore_hit(struct wlr_scene_node *node) {
	if (!node || !node->data) {
		return false;
	}
	return ((MangoSceneNode *)node->data)->ignore_hit;
}

void mango_scene_buffer_set_geometry(struct wlr_scene_buffer *buffer,
									 bool enabled, int32_t x, int32_t y,
									 const struct wlr_fbox *src, int32_t width,
									 int32_t height,
									 enum wlr_scale_filter_mode filter_mode) {
	if (!buffer || !src || width <= 0 || height <= 0) {
		return;
	}

	bool enabled_changed = buffer->node.enabled != enabled;
	bool position_changed = buffer->node.x != x || buffer->node.y != y;
	bool source_changed = !wlr_fbox_equal(&buffer->src_box, src);
	bool size_changed =
		buffer->dst_width != width || buffer->dst_height != height;
	bool filter_changed = buffer->filter_mode != filter_mode;

	if (enabled_changed) {
		buffer->node.x = x;
		buffer->node.y = y;
		buffer->src_box = *src;
		buffer->dst_width = width;
		buffer->dst_height = height;
		buffer->filter_mode = filter_mode;
		wlr_scene_node_set_enabled(&buffer->node, enabled);
	} else if (position_changed) {
		buffer->src_box = *src;
		buffer->dst_width = width;
		buffer->dst_height = height;
		buffer->filter_mode = filter_mode;
		wlr_scene_node_set_position(&buffer->node, x, y);
	} else if (size_changed) {
		buffer->node.x = x;
		buffer->node.y = y;
		buffer->src_box = *src;
		buffer->filter_mode = filter_mode;
		wlr_scene_buffer_set_dest_size(buffer, width, height);
	} else if (source_changed) {
		buffer->node.x = x;
		buffer->node.y = y;
		buffer->dst_width = width;
		buffer->dst_height = height;
		buffer->filter_mode = filter_mode;
		wlr_scene_buffer_set_source_box(buffer, src);
	} else if (filter_changed) {
		wlr_scene_buffer_set_filter_mode(buffer, filter_mode);
	}
}

/* Size of a scene node, mirroring wlroots' internal scene_node_get_size() for
 * the node kinds the canvas can transform. */
static void scene_node_size(struct wlr_scene_node *node, int32_t *width,
							int32_t *height) {
	*width = 0;
	*height = 0;

	switch (node->type) {
	case WLR_SCENE_NODE_RECT: {
		struct wlr_scene_rect *rect = wlr_scene_rect_from_node(node);
		*width = rect->width;
		*height = rect->height;
		break;
	}
	case WLR_SCENE_NODE_BUFFER: {
		struct wlr_scene_buffer *buffer = wlr_scene_buffer_from_node(node);
		if (buffer->dst_width > 0 && buffer->dst_height > 0) {
			*width = buffer->dst_width;
			*height = buffer->dst_height;
		} else {
			*width = buffer->WLR_PRIVATE.buffer_width;
			*height = buffer->WLR_PRIVATE.buffer_height;
			wlr_output_transform_coords(buffer->transform, width, height);
		}
		break;
	}
	case WLR_SCENE_NODE_SHADOW: {
		struct wlr_scene_shadow *shadow = wlr_scene_shadow_from_node(node);
		*width = shadow->width;
		*height = shadow->height;
		break;
	}
	case WLR_SCENE_NODE_BLUR: {
		struct wlr_scene_blur *blur = wlr_scene_blur_from_node(node);
		*width = blur->width;
		*height = blur->height;
		break;
	}
	case WLR_SCENE_NODE_OPTIMIZED_BLUR: {
		struct wlr_scene_optimized_blur *blur =
			wlr_scene_optimized_blur_from_node(node);
		*width = blur->width;
		*height = blur->height;
		break;
	}
	default:
		break;
	}
}

/*
 * Infinite Canvas scene transform.
 *
 * The canvas camera (pan + zoom) is applied to a scene subtree by rewriting the
 * geometry of every node in it:
 *
 *   - node positions are scaled around the viewport center,
 *   - buffer destination sizes, rect/shadow/blur sizes are scaled,
 *   - corner radii and clipped regions are scaled,
 *   - a buffer input callback inverts the scale for pointer hit testing.
 *
 * wlroots has no per-tree transform, so the original ("base") values are kept
 * in an addon attached to each node. Mango keeps writing unscaled geometry
 * (layout, animations, ...), so before every frame the transform detects those
 * external writes, adopts them as the new base and re-applies the scale.
 */

typedef struct CanvasNodeState {
	struct wlr_addon addon;
	bool initialized;
	double zoom;

	/* Last values this transform wrote, used to detect external writes. */
	int32_t applied_x, applied_y;
	int32_t applied_width, applied_height;

	/* Untransformed values. */
	int32_t base_x, base_y;
	int32_t base_width, base_height;

	bool buffer_auto_size;
	int32_t source_width, source_height;
	wlr_scene_buffer_point_accepts_input_func_t original_input;
	enum wlr_scale_filter_mode base_filter, applied_filter;

	struct clipped_region base_region, applied_region;
	struct fx_corner_radii base_corners, applied_corners;
	int32_t base_corner_radius, applied_corner_radius;
	/* Buffer opaque regions are expressed in node-local coordinates and
	 * must follow the canvas scale, otherwise the renderer culls the
	 * background over areas that are actually transparent. */
	pixman_region32_t base_opaque_region, applied_opaque_region;
} CanvasNodeState;

static const char canvas_addon_owner;

static void canvas_addon_destroy(struct wlr_addon *addon) {
	CanvasNodeState *state = wl_container_of(addon, state, addon);
	wlr_addon_finish(addon);
	pixman_region32_fini(&state->base_opaque_region);
	pixman_region32_fini(&state->applied_opaque_region);
	free(state);
}

static const struct wlr_addon_interface canvas_addon_impl = {
	.name = "mango_canvas",
	.destroy = canvas_addon_destroy,
};

static CanvasNodeState *canvas_state_lookup(struct wlr_scene_node *node) {
	if (!node)
		return NULL;

	struct wlr_addon *addon = wlr_addon_find(&node->addons, &canvas_addon_owner,
											&canvas_addon_impl);
	if (!addon)
		return NULL;

	CanvasNodeState *state;
	return wl_container_of(addon, state, addon);
}

static CanvasNodeState *canvas_state_get(struct wlr_scene_node *node) {
	CanvasNodeState *state = canvas_state_lookup(node);
	if (state)
		return state;

	state = calloc(1, sizeof(*state));
	if (!state)
		return NULL;

	state->zoom = 1.0;
	pixman_region32_init(&state->base_opaque_region);
	pixman_region32_init(&state->applied_opaque_region);
	wlr_addon_init(&state->addon, &node->addons, &canvas_addon_owner,
				   &canvas_addon_impl);
	return state;
}

static bool canvas_zoom_is_identity(double zoom) {
	return fabs(zoom - 1.0) < 0.000001;
}

static int32_t canvas_round(double value) {
	if (value >= INT32_MAX)
		return INT32_MAX;
	if (value <= INT32_MIN)
		return INT32_MIN;
	return (int32_t)llround(value);
}

static int32_t canvas_length(int32_t value, double zoom) {
	if (value <= 0)
		return 0;
	int32_t scaled = canvas_round((double)value * zoom);
	return scaled < 1 ? 1 : scaled;
}

static void canvas_scale_pixman_region(pixman_region32_t *dest,
									   const pixman_region32_t *src, double zoom) {
	pixman_region32_clear(dest);
	if (canvas_zoom_is_identity(zoom)) {
		pixman_region32_copy(dest, src);
		return;
	}

	int nrects = pixman_region32_n_rects(src);
	pixman_box32_t *rects = pixman_region32_rectangles(
		(pixman_region32_t *)src, &nrects);
	for (int i = 0; i < nrects; i++) {
		int32_t x1 = canvas_round(rects[i].x1 * zoom);
		int32_t y1 = canvas_round(rects[i].y1 * zoom);
		int32_t x2 = canvas_round(rects[i].x2 * zoom);
		int32_t y2 = canvas_round(rects[i].y2 * zoom);
		if (x2 > x1 && y2 > y1)
			pixman_region32_union_rect(dest, dest, x1, y1, x2 - x1, y2 - y1);
	}
}

/* Absolute position of `value` (canvas coordinates) under the camera. */
static int32_t canvas_position(int32_t value, double zoom, int32_t origin) {
	return canvas_round(origin + ((double)value - origin) * zoom);
}

static void canvas_buffer_source_size(struct wlr_scene_buffer *buffer,
									  int32_t *width, int32_t *height) {
	struct wlr_scene_surface *scene_surface =
		wlr_scene_surface_try_from_buffer(buffer);

	if (scene_surface && scene_surface->surface &&
		scene_surface->surface->current.width > 0 &&
		scene_surface->surface->current.height > 0) {
		/* Surface buffers are sized in buffer pixels. The canvas geometry
		 * must use the surface's logical size instead: clients that ignore
		 * fractional-scale use an integer buffer scale, and adopting the
		 * raw pixel size as base would multiply the window size on every
		 * scale change. */
		*width = scene_surface->surface->current.width;
		*height = scene_surface->surface->current.height;
		return;
	}

	*width = buffer->WLR_PRIVATE.buffer_width;
	*height = buffer->WLR_PRIVATE.buffer_height;
	wlr_output_transform_coords(buffer->transform, width, height);
}

static struct fx_corner_radii canvas_scale_corners(struct fx_corner_radii corners,
												   double zoom) {
	return corner_radii_new(canvas_round(corners.top_left * zoom),
							canvas_round(corners.top_right * zoom),
							canvas_round(corners.bottom_right * zoom),
							canvas_round(corners.bottom_left * zoom));
}

static struct clipped_region canvas_scale_region(struct clipped_region region,
												double zoom) {
	region.area.x = canvas_round(region.area.x * zoom);
	region.area.y = canvas_round(region.area.y * zoom);
	region.area.width = canvas_length(region.area.width, zoom);
	region.area.height = canvas_length(region.area.height, zoom);
	region.corners = canvas_scale_corners(region.corners, zoom);
	return region;
}

static bool canvas_region_equal(const struct clipped_region *a,
								const struct clipped_region *b) {
	return a->area.x == b->area.x && a->area.y == b->area.y &&
		   a->area.width == b->area.width && a->area.height == b->area.height &&
		   fx_corner_radii_eq(a->corners, b->corners);
}

static bool canvas_buffer_point_accepts_input(struct wlr_scene_buffer *buffer,
											 double *sx, double *sy) {
	CanvasNodeState *state = canvas_state_lookup(&buffer->node);
	if (!state || state->zoom <= 0.0)
		return true;

	*sx /= state->zoom;
	*sy /= state->zoom;

	return !state->original_input || state->original_input(buffer, sx, sy);
}

static void canvas_capture_node(struct wlr_scene_node *node,
								CanvasNodeState *state) {
	int32_t width = 0, height = 0;
	scene_node_size(node, &width, &height);

	state->base_x = state->applied_x = node->x;
	state->base_y = state->applied_y = node->y;
	state->base_width = state->applied_width = width;
	state->base_height = state->applied_height = height;

	switch (node->type) {
	case WLR_SCENE_NODE_BUFFER: {
		struct wlr_scene_buffer *buffer = wlr_scene_buffer_from_node(node);
		int32_t source_width = 0, source_height = 0;
		canvas_buffer_source_size(buffer, &source_width, &source_height);

		state->source_width = source_width;
		state->source_height = source_height;
		state->buffer_auto_size =
			buffer->dst_width <= 0 && buffer->dst_height <= 0;
		state->base_width =
			state->buffer_auto_size ? source_width : buffer->dst_width;
		state->base_height =
			state->buffer_auto_size ? source_height : buffer->dst_height;
		state->applied_width = buffer->dst_width;
		state->applied_height = buffer->dst_height;
		state->original_input = buffer->point_accepts_input;
		state->base_filter = state->applied_filter = buffer->filter_mode;
		state->base_corners = state->applied_corners = buffer->corners;
		pixman_region32_copy(&state->base_opaque_region,
							 &buffer->opaque_region);
		pixman_region32_copy(&state->applied_opaque_region,
							 &buffer->opaque_region);
		break;
	}
	case WLR_SCENE_NODE_RECT: {
		struct wlr_scene_rect *rect = wlr_scene_rect_from_node(node);
		state->base_region = state->applied_region = rect->clipped_region;
		state->base_corners = state->applied_corners = rect->corners;
		break;
	}
	case WLR_SCENE_NODE_SHADOW: {
		struct wlr_scene_shadow *shadow = wlr_scene_shadow_from_node(node);
		state->base_region = state->applied_region = shadow->clipped_region;
		state->base_corner_radius = state->applied_corner_radius =
			shadow->corner_radius;
		break;
	}
	case WLR_SCENE_NODE_BLUR: {
		struct wlr_scene_blur *blur = wlr_scene_blur_from_node(node);
		state->base_region = state->applied_region = blur->clipped_region;
		state->base_corners = state->applied_corners = blur->corners;
		break;
	}
	default:
		break;
	}

	state->initialized = true;
}

/* Mango keeps mutating nodes between camera changes. Anything that differs
 * from what this transform wrote last is an external write and becomes the new
 * base value. */
static void canvas_update_base(struct wlr_scene_node *node,
							   CanvasNodeState *state) {
	if (node->x != state->applied_x)
		state->base_x = node->x;
	if (node->y != state->applied_y)
		state->base_y = node->y;

	switch (node->type) {
	case WLR_SCENE_NODE_BUFFER: {
		struct wlr_scene_buffer *buffer = wlr_scene_buffer_from_node(node);
		int32_t source_width = 0, source_height = 0;
		canvas_buffer_source_size(buffer, &source_width, &source_height);

		if (buffer->dst_width != state->applied_width ||
			buffer->dst_height != state->applied_height) {
			/* Animation / resize / scaling wrote a new destination size. */
			state->buffer_auto_size =
				buffer->dst_width <= 0 && buffer->dst_height <= 0;
			state->base_width = state->buffer_auto_size ? source_width
														: buffer->dst_width;
			state->base_height = state->buffer_auto_size ? source_height
														 : buffer->dst_height;
		} else if (state->buffer_auto_size &&
				   (source_width != state->source_width ||
					source_height != state->source_height)) {
			state->base_width = source_width;
			state->base_height = source_height;
		}

		state->source_width = source_width;
		state->source_height = source_height;

		if (buffer->point_accepts_input != canvas_buffer_point_accepts_input)
			state->original_input = buffer->point_accepts_input;
		if (buffer->filter_mode != state->applied_filter)
			state->base_filter = buffer->filter_mode;
		if (!fx_corner_radii_eq(buffer->corners, state->applied_corners))
			state->base_corners = buffer->corners;
		if (!pixman_region32_equal(&buffer->opaque_region,
								   &state->applied_opaque_region))
			pixman_region32_copy(&state->base_opaque_region,
								 &buffer->opaque_region);
		break;
	}
	case WLR_SCENE_NODE_RECT: {
		struct wlr_scene_rect *rect = wlr_scene_rect_from_node(node);
		if (rect->width != state->applied_width)
			state->base_width = rect->width;
		if (rect->height != state->applied_height)
			state->base_height = rect->height;
		if (!canvas_region_equal(&rect->clipped_region, &state->applied_region))
			state->base_region = rect->clipped_region;
		if (!fx_corner_radii_eq(rect->corners, state->applied_corners))
			state->base_corners = rect->corners;
		break;
	}
	case WLR_SCENE_NODE_SHADOW: {
		struct wlr_scene_shadow *shadow = wlr_scene_shadow_from_node(node);
		if (shadow->width != state->applied_width)
			state->base_width = shadow->width;
		if (shadow->height != state->applied_height)
			state->base_height = shadow->height;
		if (!canvas_region_equal(&shadow->clipped_region,
								 &state->applied_region))
			state->base_region = shadow->clipped_region;
		if (shadow->corner_radius != state->applied_corner_radius)
			state->base_corner_radius = shadow->corner_radius;
		break;
	}
	case WLR_SCENE_NODE_BLUR: {
		struct wlr_scene_blur *blur = wlr_scene_blur_from_node(node);
		if (blur->width != state->applied_width)
			state->base_width = blur->width;
		if (blur->height != state->applied_height)
			state->base_height = blur->height;
		if (!canvas_region_equal(&blur->clipped_region, &state->applied_region))
			state->base_region = blur->clipped_region;
		if (!fx_corner_radii_eq(blur->corners, state->applied_corners))
			state->base_corners = blur->corners;
		break;
	}
	case WLR_SCENE_NODE_OPTIMIZED_BLUR: {
		struct wlr_scene_optimized_blur *blur =
			wlr_scene_optimized_blur_from_node(node);
		if (blur->width != state->applied_width)
			state->base_width = blur->width;
		if (blur->height != state->applied_height)
			state->base_height = blur->height;
		break;
	}
	default:
		break;
	}
}

static void canvas_apply_node(struct wlr_scene_node *node, double zoom,
							  int32_t origin_x, int32_t origin_y,
							  int32_t parent_base_x, int32_t parent_base_y,
							  int32_t parent_applied_x,
							  int32_t parent_applied_y) {
	CanvasNodeState *state = canvas_state_get(node);
	if (!state)
		return;

	if (!state->initialized)
		canvas_capture_node(node, state);
	else
		canvas_update_base(node, state);

	int32_t base_x = parent_base_x + state->base_x;
	int32_t base_y = parent_base_y + state->base_y;

	/* Round only once per node, on the absolute position, so nested trees do
	 * not accumulate rounding error. */
	int32_t applied_x = canvas_position(base_x, zoom, origin_x);
	int32_t applied_y = canvas_position(base_y, zoom, origin_y);
	int32_t local_x = applied_x - parent_applied_x;
	int32_t local_y = applied_y - parent_applied_y;

	if (node->x != local_x || node->y != local_y)
		wlr_scene_node_set_position(node, local_x, local_y);

	int32_t width = canvas_length(state->base_width, zoom);
	int32_t height = canvas_length(state->base_height, zoom);

	switch (node->type) {
	case WLR_SCENE_NODE_RECT: {
		struct wlr_scene_rect *rect = wlr_scene_rect_from_node(node);
		if (rect->width != width || rect->height != height)
			wlr_scene_rect_set_size(rect, width, height);

		struct fx_corner_radii corners =
			canvas_scale_corners(state->base_corners, zoom);
		if (!fx_corner_radii_eq(rect->corners, corners))
			wlr_scene_rect_set_corner_radii(rect, corners);

		struct clipped_region region =
			canvas_scale_region(state->base_region, zoom);
		if (!canvas_region_equal(&rect->clipped_region, &region))
			wlr_scene_rect_set_clipped_region(rect, region);

		state->applied_corners = corners;
		state->applied_region = region;
		break;
	}
	case WLR_SCENE_NODE_BUFFER: {
		struct wlr_scene_buffer *buffer = wlr_scene_buffer_from_node(node);

		if (state->buffer_auto_size && canvas_zoom_is_identity(zoom)) {
			if (buffer->dst_width != 0 || buffer->dst_height != 0)
				wlr_scene_buffer_set_dest_size(buffer, 0, 0);
		} else if (width > 0 && height > 0 &&
				   (buffer->dst_width != width ||
					buffer->dst_height != height)) {
			wlr_scene_buffer_set_dest_size(buffer, width, height);
		}

		struct fx_corner_radii corners =
			canvas_scale_corners(state->base_corners, zoom);
		if (!fx_corner_radii_eq(buffer->corners, corners))
			wlr_scene_buffer_set_corner_radii(buffer, corners);

		enum wlr_scale_filter_mode filter =
			(config.canvas_filter_nearest && zoom > 1.0 + 0.000001)
				? WLR_SCALE_FILTER_NEAREST
				: state->base_filter;
		if (buffer->filter_mode != filter)
			wlr_scene_buffer_set_filter_mode(buffer, filter);
		state->applied_filter = buffer->filter_mode;

		if (canvas_zoom_is_identity(zoom)) {
			if (buffer->point_accepts_input ==
				canvas_buffer_point_accepts_input)
				buffer->point_accepts_input = state->original_input;
		} else {
			buffer->point_accepts_input = canvas_buffer_point_accepts_input;
		}

		canvas_scale_pixman_region(&state->applied_opaque_region,
								   &state->base_opaque_region, zoom);
		if (!pixman_region32_equal(&buffer->opaque_region,
								   &state->applied_opaque_region))
			wlr_scene_buffer_set_opaque_region(buffer,
											   &state->applied_opaque_region);

		state->applied_corners = corners;
		break;
	}
	case WLR_SCENE_NODE_SHADOW: {
		struct wlr_scene_shadow *shadow = wlr_scene_shadow_from_node(node);
		if (shadow->width != width || shadow->height != height)
			wlr_scene_shadow_set_size(shadow, width, height);

		int32_t radius = canvas_length(state->base_corner_radius, zoom);
		if (shadow->corner_radius != radius)
			wlr_scene_shadow_set_corner_radius(shadow, radius);

		struct clipped_region region =
			canvas_scale_region(state->base_region, zoom);
		if (!canvas_region_equal(&shadow->clipped_region, &region))
			wlr_scene_shadow_set_clipped_region(shadow, region);

		state->applied_corner_radius = radius;
		state->applied_region = region;
		break;
	}
	case WLR_SCENE_NODE_BLUR: {
		struct wlr_scene_blur *blur = wlr_scene_blur_from_node(node);
		if (blur->width != width || blur->height != height)
			wlr_scene_blur_set_size(blur, width, height);

		struct fx_corner_radii corners =
			canvas_scale_corners(state->base_corners, zoom);
		if (!fx_corner_radii_eq(blur->corners, corners))
			wlr_scene_blur_set_corner_radii(blur, corners);

		struct clipped_region region =
			canvas_scale_region(state->base_region, zoom);
		if (!canvas_region_equal(&blur->clipped_region, &region))
			wlr_scene_blur_set_clipped_region(blur, region);

		state->applied_corners = corners;
		state->applied_region = region;
		break;
	}
	case WLR_SCENE_NODE_OPTIMIZED_BLUR: {
		struct wlr_scene_optimized_blur *blur =
			wlr_scene_optimized_blur_from_node(node);
		if (blur->width != width || blur->height != height)
			wlr_scene_optimized_blur_set_size(blur, width, height);
		break;
	}
	default:
		break;
	}

	state->zoom = zoom;
	state->applied_x = node->x;
	state->applied_y = node->y;
	if (node->type == WLR_SCENE_NODE_BUFFER) {
		struct wlr_scene_buffer *buffer = wlr_scene_buffer_from_node(node);
		state->applied_width = buffer->dst_width;
		state->applied_height = buffer->dst_height;
	} else {
		state->applied_width = width;
		state->applied_height = height;
	}

	if (node->type == WLR_SCENE_NODE_TREE) {
		struct wlr_scene_tree *tree = wlr_scene_tree_from_node(node);
		struct wlr_scene_node *child;
		wl_list_for_each(child, &tree->children, link)
			canvas_apply_node(child, zoom, origin_x, origin_y, base_x, base_y,
							  applied_x, applied_y);
	}
}

void mango_scene_tree_apply_canvas_zoom(struct wlr_scene_tree *tree,
									   double zoom, int32_t origin_x,
									   int32_t origin_y) {
	if (!tree || !isfinite(zoom) || zoom <= 0.0)
		return;

	struct wlr_scene_node *node;
	wl_list_for_each(node, &tree->children, link)
		canvas_apply_node(node, zoom, origin_x, origin_y, 0, 0, 0, 0);
}

/* Put every transformed node of this subtree back where Mango left it. Values
 * that changed externally since the last camera update are left alone. */
static void canvas_restore_node(struct wlr_scene_node *node) {
	CanvasNodeState *state = canvas_state_lookup(node);

	if (state && state->initialized) {
		if (node->x == state->applied_x && node->y == state->applied_y &&
			(state->base_x != node->x || state->base_y != node->y))
			wlr_scene_node_set_position(node, state->base_x, state->base_y);

		switch (node->type) {
		case WLR_SCENE_NODE_BUFFER: {
			struct wlr_scene_buffer *buffer =
				wlr_scene_buffer_from_node(node);
			if (buffer->dst_width == state->applied_width &&
				buffer->dst_height == state->applied_height) {
				if (state->buffer_auto_size) {
					if (buffer->dst_width != 0 || buffer->dst_height != 0)
						wlr_scene_buffer_set_dest_size(buffer, 0, 0);
				} else if (buffer->dst_width != state->base_width ||
						   buffer->dst_height != state->base_height) {
					wlr_scene_buffer_set_dest_size(buffer, state->base_width,
												   state->base_height);
				}
			}
			if (buffer->point_accepts_input ==
				canvas_buffer_point_accepts_input)
				buffer->point_accepts_input = state->original_input;
			if (buffer->filter_mode == state->applied_filter &&
				buffer->filter_mode != state->base_filter)
				wlr_scene_buffer_set_filter_mode(buffer, state->base_filter);
			if (fx_corner_radii_eq(buffer->corners, state->applied_corners) &&
				!fx_corner_radii_eq(state->base_corners,
									state->applied_corners))
				wlr_scene_buffer_set_corner_radii(buffer,
												 state->base_corners);
			if (pixman_region32_equal(&buffer->opaque_region,
									  &state->applied_opaque_region) &&
				!pixman_region32_equal(&state->base_opaque_region,
									   &state->applied_opaque_region))
				wlr_scene_buffer_set_opaque_region(buffer,
												   &state->base_opaque_region);
			break;
		}
		case WLR_SCENE_NODE_RECT: {
			struct wlr_scene_rect *rect = wlr_scene_rect_from_node(node);
			if ((rect->width == state->applied_width &&
				 rect->height == state->applied_height) &&
				(rect->width != state->base_width ||
				 rect->height != state->base_height))
				wlr_scene_rect_set_size(rect, state->base_width,
										state->base_height);
			if (fx_corner_radii_eq(rect->corners, state->applied_corners) &&
				!fx_corner_radii_eq(state->base_corners,
									state->applied_corners))
				wlr_scene_rect_set_corner_radii(rect, state->base_corners);
			if (canvas_region_equal(&rect->clipped_region,
									&state->applied_region) &&
				!canvas_region_equal(&state->base_region,
									 &state->applied_region))
				wlr_scene_rect_set_clipped_region(rect, state->base_region);
			break;
		}
		case WLR_SCENE_NODE_SHADOW: {
			struct wlr_scene_shadow *shadow =
				wlr_scene_shadow_from_node(node);
			if ((shadow->width == state->applied_width &&
				 shadow->height == state->applied_height) &&
				(shadow->width != state->base_width ||
				 shadow->height != state->base_height))
				wlr_scene_shadow_set_size(shadow, state->base_width,
										  state->base_height);
			if (shadow->corner_radius == state->applied_corner_radius &&
				state->base_corner_radius != state->applied_corner_radius)
				wlr_scene_shadow_set_corner_radius(
					shadow, state->base_corner_radius);
			if (canvas_region_equal(&shadow->clipped_region,
									&state->applied_region) &&
				!canvas_region_equal(&state->base_region,
									 &state->applied_region))
				wlr_scene_shadow_set_clipped_region(shadow,
												   state->base_region);
			break;
		}
		case WLR_SCENE_NODE_BLUR: {
			struct wlr_scene_blur *blur = wlr_scene_blur_from_node(node);
			if ((blur->width == state->applied_width &&
				 blur->height == state->applied_height) &&
				(blur->width != state->base_width ||
				 blur->height != state->base_height))
				wlr_scene_blur_set_size(blur, state->base_width,
										state->base_height);
			if (fx_corner_radii_eq(blur->corners, state->applied_corners) &&
				!fx_corner_radii_eq(state->base_corners,
									state->applied_corners))
				wlr_scene_blur_set_corner_radii(blur, state->base_corners);
			if (canvas_region_equal(&blur->clipped_region,
									&state->applied_region) &&
				!canvas_region_equal(&state->base_region,
									 &state->applied_region))
				wlr_scene_blur_set_clipped_region(blur, state->base_region);
			break;
		}
		case WLR_SCENE_NODE_OPTIMIZED_BLUR: {
			struct wlr_scene_optimized_blur *blur =
				wlr_scene_optimized_blur_from_node(node);
			if ((blur->width == state->applied_width &&
				 blur->height == state->applied_height) &&
				(blur->width != state->base_width ||
				 blur->height != state->base_height))
				wlr_scene_optimized_blur_set_size(blur, state->base_width,
												 state->base_height);
			break;
		}
		default:
			break;
		}
	}

	if (state) {
		wlr_addon_finish(&state->addon);
		pixman_region32_fini(&state->base_opaque_region);
		pixman_region32_fini(&state->applied_opaque_region);
		free(state);
	}

	if (node->type == WLR_SCENE_NODE_TREE) {
		struct wlr_scene_tree *tree = wlr_scene_tree_from_node(node);
		struct wlr_scene_node *child, *tmp;
		wl_list_for_each_safe(child, tmp, &tree->children, link)
			canvas_restore_node(child);
	}
}

void mango_scene_node_restore_canvas(struct wlr_scene_node *node) {
	if (!node)
		return;
	canvas_restore_node(node);
}

/* Mirrors wlroots' scene_node_at_iterator() acceptance rules. On success
 * *rx / *ry hold the node-local coordinates (a callback may rewrite them). */
static bool scene_node_accepts_input(struct wlr_scene_node *node, double *rx,
									double *ry) {
	switch (node->type) {
	case WLR_SCENE_NODE_BUFFER: {
		struct wlr_scene_buffer *buffer = wlr_scene_buffer_from_node(node);
		return !buffer->point_accepts_input ||
			   buffer->point_accepts_input(buffer, rx, ry);
	}
	case WLR_SCENE_NODE_RECT: {
		struct wlr_scene_rect *rect = wlr_scene_rect_from_node(node);
		if (!rect->accepts_input) {
			return false;
		}
		if (!wlr_box_empty(&rect->clipped_region.area) &&
			wlr_box_contains_point(&rect->clipped_region.area, *rx, *ry)) {
			return false;
		}
		return true;
	}
	default:
		/* Shadows/blurs never take input. */
		return false;
	}
}

static bool scene_node_contains_point(struct wlr_scene_node *node, double px,
									 double py, int32_t lx, int32_t ly) {
	int32_t width = 0, height = 0;
	struct wlr_box node_box = {.x = lx, .y = ly};

	scene_node_size(node, &width, &height);
	node_box.width = width;
	node_box.height = height;

	return wlr_box_contains_point(&node_box, px, py);
}

/*
 * wlroots offers no hook to skip a node during hit-testing, so walk the tree
 * ourselves and prune pointer-transparent subtrees instead. wlr_scene_node_at()
 * would otherwise return a node with ignore_hit set.
 */
static bool scene_node_search(struct wlr_scene_node *node, double px, double py,
							 int32_t lx, int32_t ly,
							 struct wlr_scene_node **result, double *rx,
							 double *ry) {
	if (!node->enabled) {
		return false;
	}

	MangoSceneNode *data = node->data;
	if (data && data->ignore_hit) {
		return false;
	}

	if (node->type == WLR_SCENE_NODE_TREE) {
		struct wlr_scene_tree *tree = wlr_scene_tree_from_node(node);
		struct wlr_scene_node *child;
		wl_list_for_each_reverse(child, &tree->children, link) {
			if (scene_node_search(child, px, py, lx + child->x, ly + child->y,
								  result, rx, ry)) {
				return true;
			}
		}
		return false;
	}

	if (node->type != WLR_SCENE_NODE_BUFFER &&
		node->type != WLR_SCENE_NODE_RECT) {
		return false;
	}

	if (!scene_node_contains_point(node, px, py, lx, ly)) {
		return false;
	}

	double local_x = px - lx;
	double local_y = py - ly;
	if (!scene_node_accepts_input(node, &local_x, &local_y)) {
		return false;
	}

	*result = node;
	*rx = local_x;
	*ry = local_y;
	return true;
}

struct wlr_scene_node *mango_scene_node_at(struct wlr_scene_node *node,
										   double lx, double ly, double *nx,
										   double *ny) {
	struct wlr_scene_node *result = NULL;
	int32_t node_x = 0, node_y = 0;
	double rx = 0, ry = 0;

	wlr_scene_node_coords(node, &node_x, &node_y);

	if (!scene_node_search(node, lx, ly, node_x, node_y, &result, &rx, &ry)) {
		return NULL;
	}

	if (result->type == WLR_SCENE_NODE_RECT) {
		CanvasNodeState *state = canvas_state_lookup(result);
		if (state && state->zoom > 0.0) {
			rx /= state->zoom;
			ry /= state->zoom;
		}
	}

	if (nx) {
		*nx = rx;
	}
	if (ny) {
		*ny = ry;
	}
	return result;
}
