// SPDX-License-Identifier: AGPL-3.0-only

// A simulated USB bus with RTL-SDR dongles, only for tests. The program does
// not contain this file. If the simulation is off, each function calls libusb.
//
// Only one receiver at a time can use the simulation.

#include <string.h>
#include <libusb.h>

#include "simulated.h"
#include "simulated_names.h"

// The file calls the real functions of libusb under these names.
#undef libusb_init
#undef libusb_exit
#undef libusb_get_device_list
#undef libusb_free_device_list
#undef libusb_get_device_descriptor
#undef libusb_get_bus_number
#undef libusb_get_port_numbers
#undef libusb_open
#undef libusb_close
#undef libusb_get_device
#undef libusb_get_string_descriptor_ascii
#undef libusb_kernel_driver_active
#undef libusb_detach_kernel_driver
#undef libusb_attach_kernel_driver
#undef libusb_claim_interface
#undef libusb_release_interface
#undef libusb_reset_device
#undef libusb_control_transfer
#undef libusb_submit_transfer
#undef libusb_cancel_transfer
#undef libusb_handle_events_timeout_completed
#undef libusb_endpoint_supports_raw_io
#undef libusb_endpoint_set_raw_io

#define MAX_DONGLES 4
#define MAX_TRANSFERS 64
#define I2C 6
#define TUNER_ADDRESS 0x34

static int on;
static struct ov_simulation sim;

// The addresses of these bytes are the devices and the handles.
static char devices[MAX_DONGLES];
static libusb_device *list_of_devices[MAX_DONGLES + 1];

static uint8_t tuner[256];
static int removed;
static uint32_t completed_transfers;
static uint8_t counter;

static struct {
	struct libusb_transfer *transfer;
	int cancelled;
} waiting[MAX_TRANSFERS];
static int waiting_count;

void ov_simulate(const struct ov_simulation *simulation)
{
	on = simulation != NULL;
	if (on)
		sim = *simulation;
	memset(tuner, 0, sizeof(tuner));
	removed = 0;
	completed_transfers = 0;
	counter = 0;
	waiting_count = 0;
}

static unsigned int number(const void *device)
{
	return (unsigned int)((const char *)device - devices);
}

int sim_init(libusb_context **usb)
{
	if (!on)
		return libusb_init(usb);
	*usb = (libusb_context *)devices;
	return 0;
}

void sim_exit(libusb_context *usb)
{
	if (!on)
		libusb_exit(usb);
}

ssize_t sim_get_device_list(libusb_context *usb, libusb_device ***list)
{
	uint32_t i;

	if (!on)
		return libusb_get_device_list(usb, list);
	for (i = 0; i < sim.dongles; i++)
		list_of_devices[i] = (libusb_device *)&devices[i];
	*list = list_of_devices;
	return removed ? 0 : (ssize_t)sim.dongles;
}

void sim_free_device_list(libusb_device **list, int unref)
{
	if (!on)
		libusb_free_device_list(list, unref);
}

int sim_get_device_descriptor(libusb_device *device,
			      struct libusb_device_descriptor *descriptor)
{
	if (!on)
		return libusb_get_device_descriptor(device, descriptor);
	memset(descriptor, 0, sizeof(*descriptor));
	descriptor->idVendor = 0x0bda;
	descriptor->idProduct = 0x2838;
	descriptor->iManufacturer = 1;
	descriptor->iProduct = 2;
	descriptor->iSerialNumber = 3;
	return 0;
}

uint8_t sim_get_bus_number(libusb_device *device)
{
	return on ? 3 : libusb_get_bus_number(device);
}

int sim_get_port_numbers(libusb_device *device, uint8_t *ports, int length)
{
	if (!on)
		return libusb_get_port_numbers(device, ports, length);
	ports[0] = 1;
	ports[1] = (uint8_t)(number(device) + 1);
	return 2;
}

int sim_open(libusb_device *device, libusb_device_handle **handle)
{
	if (!on)
		return libusb_open(device, handle);
	if (sim.open_result == 0)
		*handle = (libusb_device_handle *)device;
	return sim.open_result;
}

void sim_close(libusb_device_handle *handle)
{
	if (!on)
		libusb_close(handle);
}

libusb_device *sim_get_device(libusb_device_handle *handle)
{
	return on ? (libusb_device *)handle : libusb_get_device(handle);
}

int sim_get_string_descriptor_ascii(libusb_device_handle *handle,
				    uint8_t index, unsigned char *text,
				    int length)
{
	static const char *const texts[] = { "", "RTLSDRBlog", "Blog V3",
					     "00000001" };

	if (!on)
		return libusb_get_string_descriptor_ascii(handle, index, text,
							  length);
	// All the dongles have the same serial number, as when they are new.
	strcpy((char *)text, texts[index]);
	return (int)strlen(texts[index]);
}

int sim_kernel_driver_active(libusb_device_handle *handle, int interface_number)
{
	return on ? 0 : libusb_kernel_driver_active(handle, interface_number);
}

int sim_detach_kernel_driver(libusb_device_handle *handle, int interface_number)
{
	return on ? 0 : libusb_detach_kernel_driver(handle, interface_number);
}

int sim_attach_kernel_driver(libusb_device_handle *handle, int interface_number)
{
	return on ? 0 : libusb_attach_kernel_driver(handle, interface_number);
}

int sim_claim_interface(libusb_device_handle *handle, int interface_number)
{
	return on ? sim.claim_result
		  : libusb_claim_interface(handle, interface_number);
}

int sim_release_interface(libusb_device_handle *handle, int interface_number)
{
	return on ? 0 : libusb_release_interface(handle, interface_number);
}

int sim_reset_device(libusb_device_handle *handle)
{
	return on ? 0 : libusb_reset_device(handle);
}

int sim_endpoint_supports_raw_io(libusb_device_handle *handle, uint8_t endpoint)
{
	return on ? 1 : libusb_endpoint_supports_raw_io(handle, endpoint);
}

int sim_endpoint_set_raw_io(libusb_device_handle *handle, uint8_t endpoint,
			    int enable)
{
	return on ? 0 : libusb_endpoint_set_raw_io(handle, endpoint, enable);
}

// The tuner sends the bits of each byte in the opposite sequence.
static uint8_t reversed(uint8_t value)
{
	uint8_t result = 0;
	int i;

	for (i = 0; i < 8; i++)
		result |= (uint8_t)(((value >> i) & 1) << (7 - i));
	return result;
}

// Returns 1 if the oscillator of the tuner is stable. As in a real tuner, this
// is not possible if the driver asks for a frequency outside its range. The
// driver does this when it sets the sample rate before the first frequency.
static int locked(void)
{
	int whole = 4 * (tuner[0x14] & 0x3f) + (tuner[0x14] >> 6) + 13;
	double oscillator = 57.6 * (whole + (tuner[0x16] * 256 + tuner[0x15]) / 65536.0);
	double frequency = oscillator / (2 << (tuner[0x10] >> 5));

	if (oscillator < 1700 || oscillator > 3900)
		return 0;
	// At the start, the driver uses 56 MHz to calibrate a filter.
	if (frequency > 60 && sim.unlocked_reads > 0) {
		sim.unlocked_reads--;
		return 0;
	}
	return 1;
}

static void read_tuner(unsigned char *data, uint16_t length)
{
	uint16_t i;

	memset(data, 0, length);
	// Register 0 identifies the tuner. Bit 6 of register 2 tells that the
	// oscillator is stable. Register 4 contains the state of the oscillator.
	for (i = 0; i < length; i++) {
		if (i == 0)
			data[i] = 0x69;
		else if (i == 2)
			data[i] = reversed(length == 3 && !locked() ? 0x3f : 0x7f);
		else if (i == 4)
			data[i] = reversed(0x20);
	}
}

int sim_control_transfer(libusb_device_handle *handle, uint8_t type,
			 uint8_t request, uint16_t value, uint16_t index,
			 unsigned char *data, uint16_t length,
			 unsigned int timeout)
{
	int block = index >> 8, i;

	if (!on)
		return libusb_control_transfer(handle, type, request, value,
					       index, data, length, timeout);
	if (removed)
		return LIBUSB_ERROR_NO_DEVICE;
	if (block == I2C && value != TUNER_ADDRESS)
		return LIBUSB_ERROR_PIPE;
	if (type & LIBUSB_ENDPOINT_IN) {
		if (block == I2C)
			read_tuner(data, length);
		else
			memset(data, 0, length);
	} else if (block == I2C) {
		if (length > 1 && sim.tuner_write_result)
			return sim.tuner_write_result;
		for (i = 1; i < length; i++)
			tuner[(uint8_t)(data[0] + i - 1)] = data[i];
	}
	return length;
}

int sim_submit_transfer(struct libusb_transfer *transfer)
{
	if (!on)
		return libusb_submit_transfer(transfer);
	if (removed)
		return LIBUSB_ERROR_NO_DEVICE;
	if (waiting_count == MAX_TRANSFERS)
		return LIBUSB_ERROR_NO_MEM;
	waiting[waiting_count].transfer = transfer;
	waiting[waiting_count].cancelled = 0;
	waiting_count++;
	return 0;
}

int sim_cancel_transfer(struct libusb_transfer *transfer)
{
	int i;

	if (!on)
		return libusb_cancel_transfer(transfer);
	for (i = 0; i < waiting_count; i++) {
		if (waiting[i].transfer == transfer) {
			waiting[i].cancelled = 1;
			return 0;
		}
	}
	return LIBUSB_ERROR_NOT_FOUND;
}

int sim_handle_events_timeout_completed(libusb_context *usb,
					struct timeval *time, int *completed)
{
	struct libusb_transfer *transfer;
	int i, cancelled = 0;

	if (!on)
		return libusb_handle_events_timeout_completed(usb, time,
							      completed);
	if (waiting_count == 0)
		return 0;
	for (i = 0; i < waiting_count; i++)
		cancelled |= waiting[i].cancelled;
	// A dongle that does not answer gives no data.
	if (sim.silent_after && completed_transfers >= sim.silent_after &&
	    !cancelled)
		return 0;

	transfer = waiting[0].transfer;
	cancelled = waiting[0].cancelled;
	waiting_count--;
	memmove(waiting, waiting + 1, (size_t)waiting_count * sizeof(waiting[0]));
	transfer->actual_length = 0;
	if (cancelled) {
		transfer->status = LIBUSB_TRANSFER_CANCELLED;
	} else {
		completed_transfers++;
		if (completed_transfers == sim.removed_at)
			removed = 1;
		if (removed) {
			transfer->status = LIBUSB_TRANSFER_NO_DEVICE;
		} else if (completed_transfers == sim.error_at) {
			transfer->status = LIBUSB_TRANSFER_ERROR;
		} else {
			transfer->status = LIBUSB_TRANSFER_COMPLETED;
			transfer->actual_length = transfer->length;
			if (completed_transfers == sim.short_at)
				transfer->actual_length = transfer->length / 2;
			// The same counter as in the test mode of the dongle.
			for (i = 0; i < transfer->actual_length; i++)
				transfer->buffer[i] = counter++;
		}
	}
	transfer->callback(transfer);
	return 0;
}
