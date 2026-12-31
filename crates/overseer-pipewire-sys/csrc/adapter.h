// SPDX-License-Identifier: AGPL-3.0-only

// A small interface to PipeWire, for src/lib.rs. Change the two files together.

#ifndef OVERSEER_PIPEWIRE_ADAPTER_H
#define OVERSEER_PIPEWIRE_ADAPTER_H

#include <stddef.h>
#include <stdint.h>

enum {
	OVPW_OK = 0,
	OVPW_NOT_AVAILABLE = 1, // refer to the message
	OVPW_NO_DEVICE = 2,
	OVPW_CHANNELS = 3, // the device has a different number of channels
};

enum {
	OVPW_END_REMOVED = 1,
	OVPW_END_RATE = 2,
	OVPW_END_FAILED = 3,
};

#define OVPW_MESSAGE_SIZE 256

struct ovpw_device {
	const char *name;
	const char *description;
	uint32_t channels;
	uint32_t rate_min;
	uint32_t rate_max;
};

// The state of the clock for one block.
struct ovpw_cycle {
	uint64_t position; // of the first frame, in frames
	uint64_t time_ns;
	uint64_t xrun; // estimated total of the lost frames
};

// All values are 0 until PipeWire tells them.
struct ovpw_status {
	uint32_t streaming;       // 1 if the stream operates
	uint32_t channels;        // of the device
	uint32_t graph_rate;      // rate of the PipeWire graph
	uint32_t device_rate;     // rate of the device
	uint32_t device_bits;     // bits of the device, 24 for floating point
	uint32_t device_volume;   // 1: the volume is 100 %, 2: it is not
	uint32_t stream_volume;   // the same for our stream
	uint32_t clock_of_device; // 1: the device is the clock, 2: it is not
	uint32_t other_source;    // 1 if a different node is connected to our stream
};

typedef void (*ovpw_device_fn)(void *user, const struct ovpw_device *device);
// In the audio thread. It must not wait or reserve memory.
typedef void (*ovpw_process_fn)(void *user, const struct ovpw_cycle *cycle,
				const uint8_t *bytes, size_t size);
// One time, after the last call of ovpw_process_fn.
typedef void (*ovpw_end_fn)(void *user, int reason, int32_t value);

struct ovpw_stream;

// Opens the library. `file` is usually libpipewire-0.3.so.0. Call it one time.
int ovpw_load(const char *file, char *message);

int ovpw_devices(ovpw_device_fn found, void *user, char *message);

// Opens a device. `channels` is the number that ovpw_devices gave.
int ovpw_open(const char *device, uint32_t rate, uint32_t channels,
	      ovpw_process_fn process, ovpw_end_fn end, void *user,
	      struct ovpw_stream **stream, char *message);

void ovpw_status(struct ovpw_stream *stream, struct ovpw_status *status);

// Starts the calls of `process`. Before this, the blocks are discarded.
void ovpw_start(struct ovpw_stream *stream);

// Closes the device. There are no calls after this function.
void ovpw_close(struct ovpw_stream *stream);

#endif
