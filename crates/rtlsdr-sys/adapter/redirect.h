// SPDX-License-Identifier: AGPL-3.0-only

// The build includes this file before each source file of the driver. Thus the
// driver calls the adapter, and its source code stays unchanged.

#ifndef OV_REDIRECT_H
#define OV_REDIRECT_H

#include <stdio.h>
#include <libusb.h>

#ifdef OV_SIMULATED
#include "simulated_names.h"
#undef libusb_open
#undef libusb_claim_interface
#undef libusb_control_transfer
#undef libusb_submit_transfer
#undef libusb_handle_events_timeout_completed
#endif

int ov_print(FILE *file, const char *format, ...);
int ov_open(libusb_device *device, libusb_device_handle **handle);
int ov_claim_interface(libusb_device_handle *handle, int interface_number);
int ov_control_transfer(libusb_device_handle *handle, uint8_t type,
			uint8_t request, uint16_t value, uint16_t index,
			unsigned char *data, uint16_t length,
			unsigned int timeout);
int ov_submit_transfer(struct libusb_transfer *transfer);
int ov_handle_events(libusb_context *usb, struct timeval *time, int *completed);

#define fprintf ov_print
#define libusb_open ov_open
#define libusb_claim_interface ov_claim_interface
#define libusb_control_transfer ov_control_transfer
#define libusb_submit_transfer ov_submit_transfer
#define libusb_handle_events_timeout_completed ov_handle_events

#endif
