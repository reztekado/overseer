// SPDX-License-Identifier: AGPL-3.0-only

// The C interface between the ASIO drivers and Rust.
//
// An ASIO driver gives no user pointer to our functions. Thus only one driver
// can be open in a process. All the functions for a driver, except the
// functions that the driver calls, must be called in the thread that opened it.

#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
	OVAS_OK = 0,
	// The message gives the reason.
	OVAS_FAILED = 1,
	OVAS_NO_DRIVER = 2,
	// This process already uses a driver.
	OVAS_BUSY = 3,
};

enum {
	// The driver asks for a new start.
	OVAS_RESET = 1,
	// The rate is now the value in `rate`. The driver gives no more samples.
	OVAS_RATE = 2,
};

enum {
	OVAS_MESSAGE_SIZE = 256,
	OVAS_NAME_SIZE = 256,
	OVAS_MAX_CHANNELS = 256,
};

// One block of samples.
typedef struct {
	// The position of the first frame since the start.
	uint64_t position;
	// The time of the first frame in nanoseconds.
	uint64_t time_ns;
	// 1 if the driver gives the position.
	uint32_t has_position;
	// 1 if the driver gives the time.
	uint32_t has_time;
	// 1 if the driver told a loss before this block.
	uint32_t lost;
} ovas_block;

typedef struct {
	// The number of inputs.
	uint32_t inputs;
	// The ASIO number of the sample format, or -1 if the inputs are different.
	int32_t format;
} ovas_info;

typedef void (*ovas_found_fn)(void* user, const char* name);
// Gets the samples of all the inputs, frame after frame. A thread of the driver
// calls it.
typedef void (*ovas_process_fn)(void* user, const ovas_block* block, const uint8_t* bytes,
                                size_t size);

// Calls `found` with the name of each driver in the Windows registry, in UTF-8.
void ovas_drivers(ovas_found_fn found, void* user);

int ovas_open(const char* name, ovas_info* info, char* message);
// Returns 1 if the driver has this rate.
int ovas_has_rate(double rate);
// Selects the rate and starts the recording. Each sample has `sample_size` bytes.
int ovas_start(double rate, uint32_t sample_size, ovas_process_fn process, void* user,
               char* message);
// Does the window messages of this thread, because some drivers need them.
// Returns the requests of the driver.
int ovas_poll(double* rate);
// After this function, the driver does not call `process` any more.
void ovas_stop(void);
void ovas_close(void);

#ifdef __cplusplus
}
#endif
