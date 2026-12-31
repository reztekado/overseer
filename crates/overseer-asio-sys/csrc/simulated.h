// SPDX-License-Identifier: AGPL-3.0-only

// The settings of the simulated ASIO driver.

#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// What occurs at block 20.
enum {
	OVAS_EVENT_NONE = 0,
	// The position jumps by 100 frames, and the driver tells a loss.
	OVAS_EVENT_JUMP = 1,
	// The driver tells a loss, but the position does not jump.
	OVAS_EVENT_OVERLOAD = 2,
	OVAS_EVENT_RESET = 3,
	// The driver asks for a reset, but it does not start again.
	OVAS_EVENT_REMOVAL = 4,
	// The rate is now 44100 Hz.
	OVAS_EVENT_RATE = 5,
};

typedef struct {
	int32_t format;
	int32_t event;
	// The driver has no position and no time.
	uint32_t no_position;
	// The driver uses the function of ASIO 1.
	uint32_t old_function;
	// The driver does not start.
	uint32_t refuse;
} ovas_simulation;

// Puts the simulated driver in place of all the drivers of the computer, but
// only for this process. Returns 1 if this is possible.
int ovas_simulated_start(void);
void ovas_simulated_set(const ovas_simulation* simulation);
int ovas_simulated_open_drivers(void);
void ovas_simulated_stop(void);

#ifdef __cplusplus
}
#endif
