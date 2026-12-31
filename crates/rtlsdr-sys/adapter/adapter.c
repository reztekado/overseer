// SPDX-License-Identifier: AGPL-3.0-only

#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include <libusb.h>

#include "adapter.h"

#ifdef OV_SIMULATED
#include "simulated_names.h"
#endif

#ifdef _MSC_VER
#define THREAD_LOCAL __declspec(thread)
#else
#define THREAD_LOCAL _Thread_local
#endif

#define DATA_ENDPOINT 0x81
// The longest time until the reception sees that it must stop.
#define STOP_CHECK_US 100000

// The bus of the tuner, and its address in the two types that overseer uses.
#define I2C_WRITE ((6 << 8) | 0x10)
#define R820T_ADDRESS 0x34
#define R828D_ADDRESS 0x74
// Page 1 of the demodulator.
#define DEMODULATOR_WRITE (0x10 | 1)

static THREAD_LOCAL struct ov_state *current;

uint32_t ov_state_size(void)
{
	return (uint32_t)sizeof(struct ov_state);
}

void ov_select(struct ov_state *state)
{
	current = state;
}

int ov_print(FILE *file, const char *format, ...)
{
	va_list arguments;
	int length;
	size_t space;

	(void)file;
	if (!current)
		return 0;
	space = sizeof(current->messages) - current->messages_length;
	va_start(arguments, format);
	length = vsnprintf(current->messages + current->messages_length, space,
			   format, arguments);
	va_end(arguments);
	if (length > 0) {
		// If the text is too long, vsnprintf writes only the first part.
		if ((size_t)length >= space)
			length = (int)space - 1;
		current->messages_length += (uint32_t)length;
	}
	return length;
}

int ov_open(libusb_device *device, libusb_device_handle **handle)
{
	uint8_t ports[7];
	int count, i;

	if (current) {
		char *text = current->connector;
		size_t space = sizeof(current->connector);
		int length = snprintf(text, space, "%u",
				      libusb_get_bus_number(device));

		count = libusb_get_port_numbers(device, ports, sizeof(ports));
		// 32 characters are sufficient for 7 ports with 3 digits each.
		for (i = 0; i < count; i++)
			length += snprintf(text + length, space - (size_t)length,
					   "%c%u", i ? '.' : '-', ports[i]);
	}
	return libusb_open(device, handle);
}

int ov_claim_interface(libusb_device_handle *handle, int interface_number)
{
	int result = libusb_claim_interface(handle, interface_number);

	// On Windows, this removes a pause between two transfers. Other systems
	// do not have it, and do not need it.
	if (result == 0 &&
	    libusb_endpoint_supports_raw_io(handle, DATA_ENDPOINT) == 1)
		libusb_endpoint_set_raw_io(handle, DATA_ENDPOINT, 1);
	return result;
}

int ov_control_transfer(libusb_device_handle *handle, uint8_t type,
			uint8_t request, uint16_t value, uint16_t index,
			unsigned char *data, uint16_t length,
			unsigned int timeout)
{
	int result = libusb_control_transfer(handle, type, request, value,
					     index, data, length, timeout);
	int i;

	if (!current)
		return result;
	if (result != length) {
		current->control_errors++;
	} else if (index == I2C_WRITE &&
		   (value == R820T_ADDRESS || value == R828D_ADDRESS)) {
		// The first byte is the number of the first register.
		for (i = 1; i < length; i++)
			current->tuner[(data[0] + i - 1) & 0xff] = data[i];
	} else if (index == DEMODULATOR_WRITE) {
		for (i = 0; i < length; i++)
			current->demodulator[((value >> 8) + i) & 0xff] = data[i];
	}
	return result;
}

static void LIBUSB_CALL transfer_complete(struct libusb_transfer *transfer)
{
	struct ov_state *state = current;

	// Only ov_receive starts transfers, and it selects the state.
	if (transfer->status == LIBUSB_TRANSFER_COMPLETED) {
		if (transfer->actual_length != transfer->length)
			state->data_errors++;
	} else if (transfer->status != LIBUSB_TRANSFER_CANCELLED) {
		state->data_errors++;
	}
	((libusb_transfer_cb_fn)state->driver_callback)(transfer);
}

int ov_submit_transfer(struct libusb_transfer *transfer)
{
	int result;

	if (transfer->callback != transfer_complete) {
		current->driver_callback = (void *)transfer->callback;
		transfer->callback = transfer_complete;
	}
	result = libusb_submit_transfer(transfer);
	// The driver ignores this error, and then has one buffer less.
	if (result < 0)
		current->data_errors++;
	return result;
}

int ov_handle_events(libusb_context *usb, struct timeval *time, int *completed)
{
	struct timeval limit = { 0, STOP_CHECK_US };

	// All calls for the reception are in one thread. Thus there is no conflict
	// between a stop from a different thread and the driver.
	if (current->must_stop(current->context))
		rtlsdr_cancel_async(current->device);
	if (time->tv_sec == 0 && time->tv_usec < limit.tv_usec)
		limit = *time;
	return libusb_handle_events_timeout_completed(usb, &limit, completed);
}

static void on_data(unsigned char *data, uint32_t length, void *context)
{
	struct ov_state *state = context;

	state->on_data(state->context, data, length, state->data_errors);
}

int ov_receive(rtlsdr_dev_t *device, struct ov_state *state,
	       uint32_t buffers, uint32_t buffer_length)
{
	int result;

	state->device = device;
	state->data_errors = 0;
	result = rtlsdr_read_async(device, on_data, state, buffers, buffer_length);
	state->device = NULL;
	return result;
}
