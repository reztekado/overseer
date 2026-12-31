// SPDX-License-Identifier: AGPL-3.0-only

// Threads: PipeWire has a loop thread for the messages and a data thread for
// the audio. All the callbacks with the name on_* are in the loop thread, but
// on_process is in the data thread. The two threads and the caller share only
// the atomic values in struct ovpw_stream.

#include "adapter.h"

#include <dlfcn.h>
#include <errno.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include <pipewire/pipewire.h>
#include <spa/param/audio/format-utils.h>
#include <spa/param/props.h>
#include <spa/pod/iter.h>

// ---------------------------------------------------------------- Library

#define FUNCTIONS(X)              \
	X(pw_init)                \
	X(pw_get_library_version) \
	X(pw_thread_loop_new)     \
	X(pw_thread_loop_destroy) \
	X(pw_thread_loop_get_loop) \
	X(pw_thread_loop_start)   \
	X(pw_thread_loop_stop)    \
	X(pw_thread_loop_lock)    \
	X(pw_thread_loop_unlock)  \
	X(pw_thread_loop_signal)  \
	X(pw_thread_loop_timed_wait) \
	X(pw_context_new)         \
	X(pw_context_destroy)     \
	X(pw_context_connect)     \
	X(pw_core_disconnect)     \
	X(pw_proxy_destroy)       \
	X(pw_properties_new)      \
	X(pw_properties_setf)     \
	X(pw_stream_new)          \
	X(pw_stream_destroy)      \
	X(pw_stream_add_listener) \
	X(pw_stream_connect)      \
	X(pw_stream_dequeue_buffer) \
	X(pw_stream_queue_buffer)

#define DECLARE(name) __typeof__(&name) name;
static struct { FUNCTIONS(DECLARE) } pw;
#undef DECLARE

static void put_message(char *message, const char *format, ...)
{
	va_list args;
	va_start(args, format);
	vsnprintf(message, OVPW_MESSAGE_SIZE, format, args);
	va_end(args);
}

int ovpw_load(const char *file, char *message)
{
	void *library = dlopen(file, RTLD_NOW | RTLD_LOCAL);
	if (library == NULL) {
		put_message(message, "%s", dlerror());
		return OVPW_NOT_AVAILABLE;
	}
#define FIND(name)                                                       \
	*(void **)&pw.name = dlsym(library, #name);                      \
	if (pw.name == NULL) {                                           \
		put_message(message, "%s has no function %s", file, #name); \
		dlclose(library);                                        \
		return OVPW_NOT_AVAILABLE;                               \
	}
	FUNCTIONS(FIND)
#undef FIND
	// The structures in the shared memory agree with the headers from 1.6.
	int major = 0, minor = 0;
	const char *version = pw.pw_get_library_version();
	if (sscanf(version, "%d.%d", &major, &minor) != 2 ||
	    major != 1 || minor < 6) {
		put_message(message, "PipeWire 1.6 or newer is necessary, but this is %s", version);
		dlclose(library);
		return OVPW_NOT_AVAILABLE;
	}
	pw.pw_init(NULL, NULL);
	return OVPW_OK;
}

// ------------------------------------------------------------- Connection

struct connection;

// A node that we watch.
struct node {
	struct connection *connection;
	struct pw_proxy *proxy;
	struct spa_hook listener;
	uint32_t id;
	char *name;
	char *description;
	uint32_t channels;
	uint32_t position[SPA_AUDIO_MAX_CHANNELS];
	uint32_t rate_min, rate_max;
	struct node *next;
};

struct connection {
	struct pw_thread_loop *loop;
	struct pw_context *context;
	struct pw_core *core;
	struct pw_registry *registry;
	struct spa_hook core_listener, registry_listener;
	struct node *nodes;
	bool outputs;        // look for outputs, not for inputs
	int waiting, done;   // numbers of the synchronization
	int error;
	struct ovpw_stream *stream; // NULL when we only list the devices
};

struct ovpw_stream {
	struct connection connection;
	struct pw_stream *stream;
	struct spa_hook stream_listener;
	struct spa_source *finish;
	struct node *own;
	uint32_t device_id;
	uint32_t rate;
	uint32_t frame_size;
	char own_name[64];
	ovpw_process_fn process;
	ovpw_end_fn end;
	void *user;
	int ended; // only in the loop thread

	struct spa_io_position *position; // only in the data thread

	atomic_llong end_reason; // the reason in the high 32 bits, and its value
	atomic_bool started;
	atomic_uint streaming, graph_rate, device_rate, device_bits;
	atomic_uint device_volume, stream_volume, clock_of_device, other_source;
	atomic_uint own_id;
};

// Asks the loop thread to end the stream. Only the first reason counts.
static void finish(struct ovpw_stream *s, int reason, int value)
{
	long long none = 0;
	long long both = (long long)reason << 32 | (uint32_t)value;
	if (atomic_compare_exchange_strong(&s->end_reason, &none, both))
		pw_loop_signal_event(pw.pw_thread_loop_get_loop(s->connection.loop), s->finish);
}

static uint32_t bits_of(uint32_t format)
{
	switch (format) {
	case SPA_AUDIO_FORMAT_S16_LE:
	case SPA_AUDIO_FORMAT_S16_BE:
	case SPA_AUDIO_FORMAT_S16P:
		return 16;
	case SPA_AUDIO_FORMAT_S24_LE:
	case SPA_AUDIO_FORMAT_S24_BE:
	case SPA_AUDIO_FORMAT_S24P:
	case SPA_AUDIO_FORMAT_S24_32_LE:
	case SPA_AUDIO_FORMAT_S24_32_BE:
	case SPA_AUDIO_FORMAT_S24_32P:
	case SPA_AUDIO_FORMAT_F32_LE:
	case SPA_AUDIO_FORMAT_F32_BE:
	case SPA_AUDIO_FORMAT_F32P:
		return 24;
	case SPA_AUDIO_FORMAT_S32_LE:
	case SPA_AUDIO_FORMAT_S32_BE:
	case SPA_AUDIO_FORMAT_S32P:
		return 32;
	default:
		return 0;
	}
}

// The formats that the device can use. The first raw format gives the channels.
static void read_enum_format(struct node *node, const struct spa_pod *param)
{
	uint32_t type, subtype;
	if (spa_format_parse(param, &type, &subtype) < 0 ||
	    type != SPA_MEDIA_TYPE_audio || subtype != SPA_MEDIA_SUBTYPE_raw)
		return;
	const struct spa_pod_prop *prop;
	uint32_t count, choice;
	if ((prop = spa_pod_find_prop(param, NULL, SPA_FORMAT_AUDIO_rate)) != NULL) {
		// All the values of a choice are rates: the default, and then
		// the limits or the list.
		const struct spa_pod *values = spa_pod_get_values(&prop->value, &count, &choice);
		const int32_t *rates = SPA_POD_BODY(values);
		if (values->type == SPA_TYPE_Int && choice != SPA_CHOICE_Step) {
			for (uint32_t i = 0; i < count; i++) {
				uint32_t rate = (uint32_t)rates[i];
				if (node->rate_min == 0 || rate < node->rate_min)
					node->rate_min = rate;
				if (rate > node->rate_max)
					node->rate_max = rate;
			}
		}
	}
	if (node->channels == 0 &&
	    (prop = spa_pod_find_prop(param, NULL, SPA_FORMAT_AUDIO_channels)) != NULL) {
		const struct spa_pod *values = spa_pod_get_values(&prop->value, &count, &choice);
		if (values->type == SPA_TYPE_Int && count > 0) {
			int32_t channels = *(const int32_t *)SPA_POD_BODY(values);
			if (channels > 0 && channels <= (int32_t)SPA_AUDIO_MAX_CHANNELS)
				node->channels = (uint32_t)channels;
		}
		prop = spa_pod_find_prop(param, NULL, SPA_FORMAT_AUDIO_position);
		if (prop != NULL)
			spa_pod_copy_array(&prop->value, SPA_TYPE_Id,
					   node->position, SPA_AUDIO_MAX_CHANNELS);
	}
}

static bool all_full(const struct spa_pod *pod)
{
	float levels[SPA_AUDIO_MAX_CHANNELS];
	uint32_t count = spa_pod_copy_array(pod, SPA_TYPE_Float, levels, SPA_AUDIO_MAX_CHANNELS);
	for (uint32_t i = 0; i < count; i++)
		if (levels[i] != 1.0f)
			return false;
	return true;
}

// 1 if all the volumes are 100 %, 2 if not, and 0 if these properties contain no
// volume. A node can have more than one set of properties.
//
// PipeWire applies softVolumes if the card has a volume control of its own, and
// channelVolumes if not. The properties do not tell which case it is, so both
// must be 100 %. For a card with its own control, this is stricter than
// necessary.
static uint32_t read_volume(const struct spa_pod *param)
{
	const struct spa_pod_object *object = (const struct spa_pod_object *)param;
	const struct spa_pod_prop *prop;
	uint32_t result = 0;

	SPA_POD_OBJECT_FOREACH(object, prop) {
		float volume = 1.0f;
		bool mute = false, full;
		switch (prop->key) {
		case SPA_PROP_volume:
			full = spa_pod_get_float(&prop->value, &volume) >= 0 && volume == 1.0f;
			break;
		case SPA_PROP_mute:
		case SPA_PROP_softMute:
			full = spa_pod_get_bool(&prop->value, &mute) >= 0 && !mute;
			break;
		case SPA_PROP_channelVolumes:
		case SPA_PROP_softVolumes:
			full = all_full(&prop->value);
			break;
		default:
			continue;
		}
		result = full && result != 2 ? 1 : 2;
	}
	return result;
}

static void on_node_param(void *data, int seq, uint32_t id, uint32_t index,
			  uint32_t next, const struct spa_pod *param)
{
	struct node *node = data;
	struct ovpw_stream *s = node->connection->stream;
	struct spa_audio_info_raw raw = { 0 };

	if (param == NULL)
		return;
	if (id == SPA_PARAM_EnumFormat) {
		read_enum_format(node, param);
	} else if (s != NULL && id == SPA_PARAM_Props) {
		uint32_t volume = spa_pod_is_object(param) ? read_volume(param) : 0;
		if (volume != 0)
			atomic_store(node == s->own ? &s->stream_volume : &s->device_volume,
				     volume);
	} else if (s != NULL && id == SPA_PARAM_Format && node != s->own) {
		if (spa_format_audio_raw_parse(param, &raw) >= 0) {
			atomic_store(&s->device_bits, bits_of(raw.format));
			atomic_store(&s->device_rate, raw.rate);
			// A different program can change the rate. PipeWire then
			// stops our stream, so on_process does not see it.
			if (atomic_load(&s->started) && raw.rate != s->rate)
				finish(s, OVPW_END_RATE, (int)raw.rate);
		}
	}
}

static const struct pw_node_events node_events = {
	PW_VERSION_NODE_EVENTS,
	.param = on_node_param,
};

static struct node *add_node(struct connection *c, uint32_t id, const char *name,
			     const char *description)
{
	struct node *node = calloc(1, sizeof(*node));
	if (node == NULL)
		return NULL;
	node->connection = c;
	node->id = id;
	node->name = strdup(name);
	node->description = strdup(description);
	node->proxy = pw_registry_bind(c->registry, id, PW_TYPE_INTERFACE_Node, PW_VERSION_NODE, 0);
	if (node->proxy != NULL)
		pw_node_add_listener((struct pw_node *)node->proxy, &node->listener,
				     &node_events, node);
	node->next = c->nodes;
	c->nodes = node;
	return node;
}

static void watch(struct node *node)
{
	uint32_t ids[] = { SPA_PARAM_Props, SPA_PARAM_Format };
	if (node->proxy != NULL)
		pw_node_subscribe_params((struct pw_node *)node->proxy, ids, SPA_N_ELEMENTS(ids));
}

static void on_global(void *data, uint32_t id, uint32_t permissions, const char *type,
		      uint32_t version, const struct spa_dict *props)
{
	struct connection *c = data;
	struct ovpw_stream *s = c->stream;
	if (props == NULL)
		return;
	if (spa_streq(type, PW_TYPE_INTERFACE_Node)) {
		const char *name = spa_dict_lookup(props, PW_KEY_NODE_NAME);
		const char *class = spa_dict_lookup(props, PW_KEY_MEDIA_CLASS);
		const char *description = spa_dict_lookup(props, PW_KEY_NODE_DESCRIPTION);
		if (name == NULL)
			return;
		if (s != NULL && s->own == NULL && spa_streq(name, s->own_name)) {
			s->own = add_node(c, id, name, name);
			if (s->own != NULL) {
				atomic_store(&s->own_id, id);
				watch(s->own);
			}
		} else if (c->outputs ? spa_streq(class, "Audio/Sink")
				      : spa_streq(class, "Audio/Source") ||
						spa_streq(class, "Audio/Source/Virtual")) {
			struct node *node = add_node(c, id, name, description ? description : name);
			if (node != NULL && node->proxy != NULL)
				pw_node_enum_params((struct pw_node *)node->proxy, 0,
						    SPA_PARAM_EnumFormat, 0, UINT32_MAX, NULL);
		}
	} else if (s != NULL && spa_streq(type, PW_TYPE_INTERFACE_Link)) {
		uint32_t output = SPA_ID_INVALID, input = SPA_ID_INVALID;
		spa_atou32(spa_dict_lookup(props, PW_KEY_LINK_OUTPUT_NODE), &output, 0);
		spa_atou32(spa_dict_lookup(props, PW_KEY_LINK_INPUT_NODE), &input, 0);
		if (input == atomic_load(&s->own_id) && output != s->device_id)
			atomic_store(&s->other_source, 1);
	}
}

static void on_global_remove(void *data, uint32_t id)
{
	struct connection *c = data;
	if (c->stream != NULL && id == c->stream->device_id)
		finish(c->stream, OVPW_END_REMOVED, 0);
}

static const struct pw_registry_events registry_events = {
	PW_VERSION_REGISTRY_EVENTS,
	.global = on_global,
	.global_remove = on_global_remove,
};

static void on_core_done(void *data, uint32_t id, int seq)
{
	struct connection *c = data;
	if (id == PW_ID_CORE) {
		c->done = seq;
		pw.pw_thread_loop_signal(c->loop, false);
	}
}

static void on_core_error(void *data, uint32_t id, int seq, int result, const char *text)
{
	struct connection *c = data;
	if (id != PW_ID_CORE)
		return;
	c->error = result != 0 ? result : -EIO;
	pw.pw_thread_loop_signal(c->loop, false);
	if (c->stream != NULL)
		finish(c->stream, OVPW_END_FAILED, c->error);
}

static const struct pw_core_events core_events = {
	PW_VERSION_CORE_EVENTS,
	.done = on_core_done,
	.error = on_core_error,
};

// Waits until PipeWire did all the previous requests. The caller has the lock.
static int synchronize(struct connection *c)
{
	c->waiting = pw_core_sync(c->core, PW_ID_CORE, 0);
	while (c->done != c->waiting && c->error == 0)
		if (pw.pw_thread_loop_timed_wait(c->loop, 5) != 0)
			c->error = -ETIMEDOUT;
	return c->error;
}

// After an error, the caller must also call disconnect().
static int connect_to_pipewire(struct connection *c, char *message)
{
	c->loop = pw.pw_thread_loop_new("overseer-pw", NULL);
	if (c->loop != NULL)
		c->context = pw.pw_context_new(pw.pw_thread_loop_get_loop(c->loop), NULL, 0);
	if (c->context == NULL || pw.pw_thread_loop_start(c->loop) != 0) {
		put_message(message, "PipeWire did not start: %s", strerror(errno));
		return OVPW_NOT_AVAILABLE;
	}
	pw.pw_thread_loop_lock(c->loop);
	c->core = pw.pw_context_connect(c->context, NULL, 0);
	if (c->core == NULL) {
		put_message(message, "The PipeWire service does not operate for this user: %s",
			    strerror(errno));
		pw.pw_thread_loop_unlock(c->loop);
		return OVPW_NOT_AVAILABLE;
	}
	pw_core_add_listener(c->core, &c->core_listener, &core_events, c);
	c->registry = pw_core_get_registry(c->core, PW_VERSION_REGISTRY, 0);
	pw_registry_add_listener(c->registry, &c->registry_listener, &registry_events, c);
	// The first time gives the nodes, and the second time their formats.
	if (synchronize(c) != 0 || synchronize(c) != 0) {
		put_message(message, "PipeWire does not answer: %s", strerror(-c->error));
		pw.pw_thread_loop_unlock(c->loop);
		return OVPW_NOT_AVAILABLE;
	}
	pw.pw_thread_loop_unlock(c->loop);
	return OVPW_OK;
}

static void disconnect(struct connection *c)
{
	// After the stop, no callback of the loop thread can occur.
	if (c->loop != NULL)
		pw.pw_thread_loop_stop(c->loop);
	while (c->nodes != NULL) {
		struct node *node = c->nodes;
		c->nodes = node->next;
		if (node->proxy != NULL)
			pw.pw_proxy_destroy(node->proxy);
		free(node->name);
		free(node->description);
		free(node);
	}
	if (c->registry != NULL)
		pw.pw_proxy_destroy((struct pw_proxy *)c->registry);
	if (c->core != NULL)
		pw.pw_core_disconnect(c->core);
	if (c->context != NULL)
		pw.pw_context_destroy(c->context);
	if (c->loop != NULL)
		pw.pw_thread_loop_destroy(c->loop);
}

int ovpw_devices(int outputs, ovpw_device_fn found, void *user, char *message)
{
	struct connection c = { .outputs = outputs != 0 };
	int result = connect_to_pipewire(&c, message);
	if (result == OVPW_OK) {
		pw.pw_thread_loop_lock(c.loop);
		for (struct node *node = c.nodes; node != NULL; node = node->next) {
			struct ovpw_device device = {
				.name = node->name,
				.description = node->description,
				.channels = node->channels,
				.rate_min = node->rate_min,
				.rate_max = node->rate_max,
			};
			found(user, &device);
		}
		pw.pw_thread_loop_unlock(c.loop);
	}
	disconnect(&c);
	return result;
}

// ----------------------------------------------------------------- Stream

static void on_finish(void *data, uint64_t count)
{
	struct ovpw_stream *s = data;
	if (s->ended)
		return;
	s->ended = 1;
	// This waits until the data thread does not use the stream.
	pw.pw_stream_destroy(s->stream);
	s->stream = NULL;
	atomic_store(&s->streaming, 0);
	long long both = atomic_load(&s->end_reason);
	s->end(s->user, (int)(both >> 32), (int32_t)(uint32_t)both);
}

static void on_state(void *data, enum pw_stream_state old, enum pw_stream_state state,
		     const char *error)
{
	struct ovpw_stream *s = data;
	atomic_store(&s->streaming, state == PW_STREAM_STATE_STREAMING);
	if (state == PW_STREAM_STATE_ERROR)
		finish(s, OVPW_END_FAILED, -EIO);
	else if (state == PW_STREAM_STATE_UNCONNECTED && old != state)
		finish(s, OVPW_END_REMOVED, 0);
}

static void on_io(void *data, uint32_t id, void *area, uint32_t size)
{
	struct ovpw_stream *s = data;
	if (id == SPA_IO_Position)
		s->position = size >= sizeof(*s->position) ? area : NULL;
}

// In the data thread.
static void on_process(void *data)
{
	struct ovpw_stream *s = data;
	struct pw_buffer *buffers[16];
	uint32_t count = 0;
	uint64_t frames = 0;

	while (count < SPA_N_ELEMENTS(buffers) &&
	       (buffers[count] = pw.pw_stream_dequeue_buffer(s->stream)) != NULL) {
		frames += buffers[count]->buffer->datas[0].chunk->size / s->frame_size;
		count++;
	}

	const struct spa_io_position *position = s->position;
	bool deliver = false;
	struct ovpw_cycle cycle = { 0 };
	if (position != NULL) {
		const struct spa_io_clock *clock = &position->clock;
		uint32_t rate = clock->rate.num == 1 ? clock->rate.denom : 0;
		atomic_store_explicit(&s->graph_rate, rate, memory_order_relaxed);
		atomic_store_explicit(&s->clock_of_device, clock->id == s->device_id ? 1 : 2,
				      memory_order_relaxed);
		deliver = atomic_load_explicit(&s->started, memory_order_acquire) &&
			  atomic_load_explicit(&s->end_reason, memory_order_relaxed) == 0;
		if (deliver && rate != s->rate) {
			finish(s, OVPW_END_RATE, (int)rate);
			deliver = false;
		}
		// The last buffer is for this cycle. Usually it is the only one.
		cycle.position = clock->position + clock->duration - frames;
		cycle.time_ns = clock->nsec;
		cycle.xrun = clock->xrun;
	}
	for (uint32_t i = 0; i < count; i++) {
		const struct spa_data *d = &buffers[i]->buffer->datas[0];
		uint32_t offset = SPA_MIN(d->chunk->offset, d->maxsize);
		uint32_t size = SPA_MIN(d->chunk->size, d->maxsize - offset);
		if (deliver && d->data != NULL)
			s->process(s->user, &cycle, SPA_PTROFF(d->data, offset, const uint8_t), size);
		cycle.position += size / s->frame_size;
		pw.pw_stream_queue_buffer(s->stream, buffers[i]);
	}
}

static const struct pw_stream_events stream_events = {
	PW_VERSION_STREAM_EVENTS,
	.state_changed = on_state,
	.io_changed = on_io,
	.process = on_process,
};

// The caller has the lock.
static int start_stream(struct ovpw_stream *s, struct node *device)
{
	static atomic_uint number;
	struct connection *c = &s->connection;
	struct pw_loop *loop = pw.pw_thread_loop_get_loop(c->loop);

	snprintf(s->own_name, sizeof(s->own_name), "overseer-input-%d-%u", (int)getpid(),
		 atomic_fetch_add(&number, 1));
	s->finish = pw_loop_add_event(loop, on_finish, s);
	struct pw_properties *props = pw.pw_properties_new(
		PW_KEY_MEDIA_TYPE, "Audio",
		PW_KEY_MEDIA_CATEGORY, "Capture",
		PW_KEY_APP_NAME, "overseer",
		PW_KEY_NODE_NAME, s->own_name,
		PW_KEY_NODE_DESCRIPTION, "overseer input",
		PW_KEY_TARGET_OBJECT, device->name,
		// Do not connect to a different device, also not later.
		PW_KEY_NODE_DONT_RECONNECT, "true",
		"node.dont-fallback", "true",
		"node.dont-move", "true",
		// Do not use the volume that the user set for an earlier stream.
		"state.restore-props", "false",
		"state.restore-target", "false",
		// Do not change the samples.
		PW_KEY_STREAM_DONT_REMIX, "true",
		"channelmix.disable", "true",
		"resample.disable", "true",
		NULL);
	if (s->finish == NULL || props == NULL)
		return -ENOMEM;
	// The full graph must operate at this rate.
	pw.pw_properties_setf(props, PW_KEY_NODE_RATE, "1/%u", s->rate);
	pw.pw_properties_setf(props, PW_KEY_NODE_FORCE_RATE, "%u", s->rate);
	pw.pw_properties_setf(props, PW_KEY_NODE_LATENCY, "%u/%u", s->rate / 48, s->rate);
	s->stream = pw.pw_stream_new(c->core, "overseer", props);
	if (s->stream == NULL)
		return -errno;
	pw.pw_stream_add_listener(s->stream, &s->stream_listener, &stream_events, s);

	uint8_t memory[4096];
	struct spa_pod_builder builder = SPA_POD_BUILDER_INIT(memory, sizeof(memory));
	struct spa_audio_info_raw info = SPA_AUDIO_INFO_RAW_INIT(
		.format = SPA_AUDIO_FORMAT_F32_LE,
		.rate = s->rate,
		.channels = device->channels);
	memcpy(info.position, device->position,
	       SPA_MIN(sizeof(info.position), sizeof(device->position)));
	const struct spa_pod *params[] = {
		spa_format_audio_raw_build(&builder, SPA_PARAM_EnumFormat, &info),
	};
	return pw.pw_stream_connect(s->stream, PW_DIRECTION_INPUT, PW_ID_ANY,
				    PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS |
					    PW_STREAM_FLAG_RT_PROCESS,
				    params, 1);
}

int ovpw_open(const char *name, uint32_t rate, uint32_t channels, ovpw_process_fn process,
	      ovpw_end_fn end, void *user, struct ovpw_stream **stream, char *message)
{
	struct ovpw_stream *s = calloc(1, sizeof(*s));
	if (s == NULL) {
		put_message(message, "There is no free memory");
		return OVPW_NOT_AVAILABLE;
	}
	s->rate = rate;
	s->process = process;
	s->end = end;
	s->user = user;
	atomic_store(&s->own_id, SPA_ID_INVALID);
	s->device_id = SPA_ID_INVALID;

	struct connection *c = &s->connection;
	int result = connect_to_pipewire(c, message);
	if (result != OVPW_OK) {
		disconnect(c);
		free(s);
		return result;
	}
	pw.pw_thread_loop_lock(c->loop);
	struct node *device = c->nodes;
	while (device != NULL && strcmp(device->name, name) != 0)
		device = device->next;
	if (device == NULL) {
		result = OVPW_NO_DEVICE;
	} else if (device->channels == 0 || device->channels != channels) {
		result = OVPW_CHANNELS;
	} else {
		s->device_id = device->id;
		s->frame_size = device->channels * sizeof(float);
		int error = start_stream(s, device);
		if (error < 0) {
			put_message(message, "PipeWire did not open the stream: %s",
				    strerror(-error));
			result = OVPW_NOT_AVAILABLE;
		} else {
			c->stream = s;
			watch(device);
		}
	}
	pw.pw_thread_loop_unlock(c->loop);
	if (result != OVPW_OK) {
		ovpw_close(s);
		return result;
	}
	*stream = s;
	return OVPW_OK;
}

void ovpw_status(struct ovpw_stream *s, struct ovpw_status *status)
{
	*status = (struct ovpw_status){
		.streaming = atomic_load(&s->streaming),
		.channels = s->frame_size / sizeof(float),
		.graph_rate = atomic_load(&s->graph_rate),
		.device_rate = atomic_load(&s->device_rate),
		.device_bits = atomic_load(&s->device_bits),
		.device_volume = atomic_load(&s->device_volume),
		.stream_volume = atomic_load(&s->stream_volume),
		.clock_of_device = atomic_load(&s->clock_of_device),
		.other_source = atomic_load(&s->other_source),
	};
}

void ovpw_start(struct ovpw_stream *s)
{
	atomic_store_explicit(&s->started, true, memory_order_release);
}

void ovpw_close(struct ovpw_stream *s)
{
	struct connection *c = &s->connection;
	pw.pw_thread_loop_lock(c->loop);
	s->ended = 1;
	c->stream = NULL;
	if (s->stream != NULL)
		pw.pw_stream_destroy(s->stream);
	s->stream = NULL;
	if (s->finish != NULL)
		pw_loop_destroy_source(pw.pw_thread_loop_get_loop(c->loop), s->finish);
	s->finish = NULL;
	pw.pw_thread_loop_unlock(c->loop);
	disconnect(c);
	free(s);
}

// ----------------------------------------------------------------- Output

struct ovpw_player {
	struct connection connection;
	struct pw_stream *stream;
	struct spa_hook listener;
	uint32_t frame_size;
	ovpw_fill_fn fill;
	void *user;
	atomic_bool ended;
};

static void on_player_state(void *data, enum pw_stream_state old, enum pw_stream_state state,
			    const char *error)
{
	struct ovpw_player *p = data;
	if (state == PW_STREAM_STATE_ERROR ||
	    (state == PW_STREAM_STATE_UNCONNECTED && old != state))
		atomic_store(&p->ended, true);
}

// In the data thread.
static void on_player_process(void *data)
{
	struct ovpw_player *p = data;
	struct pw_buffer *buffer = pw.pw_stream_dequeue_buffer(p->stream);
	if (buffer == NULL)
		return;
	struct spa_data *d = &buffer->buffer->datas[0];
	uint32_t frames = d->data != NULL ? d->maxsize / p->frame_size : 0;
	if (buffer->requested != 0)
		frames = SPA_MIN(frames, buffer->requested);
	if (frames > 0)
		p->fill(p->user, d->data, (size_t)frames * p->frame_size);
	d->chunk->offset = 0;
	d->chunk->stride = (int32_t)p->frame_size;
	d->chunk->size = frames * p->frame_size;
	pw.pw_stream_queue_buffer(p->stream, buffer);
}

static const struct pw_stream_events player_events = {
	PW_VERSION_STREAM_EVENTS,
	.state_changed = on_player_state,
	.process = on_player_process,
};

// The caller has the lock.
static int start_player(struct ovpw_player *p, const char *device, uint32_t rate,
			uint32_t channels)
{
	struct pw_properties *props = pw.pw_properties_new(
		PW_KEY_MEDIA_TYPE, "Audio",
		PW_KEY_MEDIA_CATEGORY, "Playback",
		PW_KEY_MEDIA_ROLE, "Music",
		PW_KEY_APP_NAME, "overseer",
		PW_KEY_NODE_NAME, "overseer-output",
		PW_KEY_NODE_DESCRIPTION, "overseer output",
		NULL);
	if (props == NULL)
		return -ENOMEM;
	if (device != NULL)
		pw.pw_properties_setf(props, PW_KEY_TARGET_OBJECT, "%s", device);
	pw.pw_properties_setf(props, PW_KEY_NODE_LATENCY, "%u/%u", rate / 48, rate);
	p->stream = pw.pw_stream_new(p->connection.core, "overseer", props);
	if (p->stream == NULL)
		return -errno;
	pw.pw_stream_add_listener(p->stream, &p->listener, &player_events, p);

	uint8_t memory[1024];
	struct spa_pod_builder builder = SPA_POD_BUILDER_INIT(memory, sizeof(memory));
	struct spa_audio_info_raw info = SPA_AUDIO_INFO_RAW_INIT(
		.format = SPA_AUDIO_FORMAT_F32_LE,
		.rate = rate,
		.channels = channels);
	info.position[0] = channels == 1 ? SPA_AUDIO_CHANNEL_MONO : SPA_AUDIO_CHANNEL_FL;
	info.position[1] = SPA_AUDIO_CHANNEL_FR;
	const struct spa_pod *params[] = {
		spa_format_audio_raw_build(&builder, SPA_PARAM_EnumFormat, &info),
	};
	return pw.pw_stream_connect(p->stream, PW_DIRECTION_OUTPUT, PW_ID_ANY,
				    PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS |
					    PW_STREAM_FLAG_RT_PROCESS,
				    params, 1);
}

int ovpw_play(const char *device, uint32_t rate, uint32_t channels, ovpw_fill_fn fill,
	      void *user, struct ovpw_player **player, char *message)
{
	struct ovpw_player *p = calloc(1, sizeof(*p));
	if (p == NULL) {
		put_message(message, "There is no free memory");
		return OVPW_NOT_AVAILABLE;
	}
	p->connection.outputs = true;
	p->frame_size = channels * sizeof(float);
	p->fill = fill;
	p->user = user;

	int result = connect_to_pipewire(&p->connection, message);
	if (result == OVPW_OK) {
		pw.pw_thread_loop_lock(p->connection.loop);
		int error = start_player(p, device, rate, channels);
		pw.pw_thread_loop_unlock(p->connection.loop);
		if (error < 0) {
			put_message(message, "PipeWire did not open the stream: %s",
				    strerror(-error));
			result = OVPW_NOT_AVAILABLE;
		}
	}
	if (result != OVPW_OK) {
		ovpw_play_close(p);
		return result;
	}
	*player = p;
	return OVPW_OK;
}

int ovpw_play_ended(struct ovpw_player *p)
{
	return atomic_load(&p->ended);
}

void ovpw_play_close(struct ovpw_player *p)
{
	struct connection *c = &p->connection;
	if (p->stream != NULL) {
		pw.pw_thread_loop_lock(c->loop);
		pw.pw_stream_destroy(p->stream);
		pw.pw_thread_loop_unlock(c->loop);
	}
	disconnect(c);
	free(p);
}
