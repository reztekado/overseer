// SPDX-License-Identifier: AGPL-3.0-only

// The adapter between the RTL-SDR driver and libusb. The driver ignores some
// USB errors, and it writes its messages to the console. The adapter records
// both. It also records the values that the driver writes to the tuner and to
// the demodulator, because they give the exact frequency and sample rate.

#ifndef OV_ADAPTER_H
#define OV_ADAPTER_H

#include <stdint.h>
#include <rtl-sdr.h>

// src/ffi.rs has the same structure. Change the two together.
struct ov_state {
	// The last values in the registers of the tuner and in page 1 of the
	// demodulator.
	uint8_t tuner[256];
	uint8_t demodulator[256];
	// The USB port, as "bus-port.port".
	char connector[32];
	// The messages of the driver, with a zero at the end.
	char messages[1024];
	uint32_t messages_length;
	// The number of control transfers that failed.
	uint32_t control_errors;
	// The number of data transfers that failed or were not complete.
	uint32_t data_errors;
	// The function that receives the samples, and the function that returns 1
	// when the reception must stop. The two get `context`.
	void (*on_data)(void *context, const uint8_t *data, uint32_t length,
			uint32_t data_errors);
	int (*must_stop)(void *context);
	void *context;
	// The driver that receives now, or NULL.
	rtlsdr_dev_t *device;
	// The original function of the driver for a complete transfer.
	void *driver_callback;
};

uint32_t ov_state_size(void);

// Selects the state for the calls of the driver in this thread. Use NULL after
// the last call.
void ov_select(struct ov_state *state);

// Receives samples until must_stop returns 1, or until the dongle is lost.
int ov_receive(rtlsdr_dev_t *device, struct ov_state *state,
	       uint32_t buffers, uint32_t buffer_length);

#endif
