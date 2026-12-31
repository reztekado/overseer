// SPDX-License-Identifier: AGPL-3.0-only

#ifndef OV_SIMULATED_H
#define OV_SIMULATED_H

#include <stdint.h>

// src/simulated.rs has the same structure. Change the two together.
struct ov_simulation {
	uint32_t dongles;
	// The results of these operations: 0, or an error of libusb.
	int32_t open_result;
	int32_t claim_result;
	int32_t tuner_write_result;
	// How many times the oscillator is not stable when the driver looks. The
	// driver looks two times for each tuning.
	uint32_t unlocked_reads;
	// The number of the transfer where each problem starts, or 0.
	uint32_t error_at;
	uint32_t short_at;
	uint32_t removed_at;
	uint32_t silent_after;
};

// Starts the simulation, or stops it if the pointer is NULL.
void ov_simulate(const struct ov_simulation *simulation);

#endif
