// SPDX-License-Identifier: AGPL-3.0-only

// Only for tests. The driver and the adapter then call the functions of
// simulated.c, which can replace the USB bus with a simulated dongle.

#ifndef OV_SIMULATED_NAMES_H
#define OV_SIMULATED_NAMES_H

int sim_init(libusb_context **usb);
void sim_exit(libusb_context *usb);
ssize_t sim_get_device_list(libusb_context *usb, libusb_device ***list);
void sim_free_device_list(libusb_device **list, int unref);
int sim_get_device_descriptor(libusb_device *device, struct
		libusb_device_descriptor *descriptor);
uint8_t sim_get_bus_number(libusb_device *device);
int sim_get_port_numbers(libusb_device *device, uint8_t *ports, int length);
int sim_open(libusb_device *device, libusb_device_handle **handle);
void sim_close(libusb_device_handle *handle);
libusb_device *sim_get_device(libusb_device_handle *handle);
int sim_get_string_descriptor_ascii(libusb_device_handle *handle, uint8_t
		index, unsigned char *text, int length);
int sim_kernel_driver_active(libusb_device_handle *handle, int number);
int sim_detach_kernel_driver(libusb_device_handle *handle, int number);
int sim_attach_kernel_driver(libusb_device_handle *handle, int number);
int sim_claim_interface(libusb_device_handle *handle, int number);
int sim_release_interface(libusb_device_handle *handle, int number);
int sim_reset_device(libusb_device_handle *handle);
int sim_control_transfer(libusb_device_handle *handle, uint8_t type, uint8_t
		request, uint16_t value, uint16_t index, unsigned char *data, uint16_t length,
		unsigned int timeout);
int sim_submit_transfer(struct libusb_transfer *transfer);
int sim_cancel_transfer(struct libusb_transfer *transfer);
int sim_handle_events_timeout_completed(libusb_context *usb, struct timeval
		*time, int *completed);
int sim_endpoint_supports_raw_io(libusb_device_handle *handle, uint8_t
		endpoint);
int sim_endpoint_set_raw_io(libusb_device_handle *handle, uint8_t endpoint,
		int enable);

#define libusb_init sim_init
#define libusb_exit sim_exit
#define libusb_get_device_list sim_get_device_list
#define libusb_free_device_list sim_free_device_list
#define libusb_get_device_descriptor sim_get_device_descriptor
#define libusb_get_bus_number sim_get_bus_number
#define libusb_get_port_numbers sim_get_port_numbers
#define libusb_open sim_open
#define libusb_close sim_close
#define libusb_get_device sim_get_device
#define libusb_get_string_descriptor_ascii sim_get_string_descriptor_ascii
#define libusb_kernel_driver_active sim_kernel_driver_active
#define libusb_detach_kernel_driver sim_detach_kernel_driver
#define libusb_attach_kernel_driver sim_attach_kernel_driver
#define libusb_claim_interface sim_claim_interface
#define libusb_release_interface sim_release_interface
#define libusb_reset_device sim_reset_device
#define libusb_control_transfer sim_control_transfer
#define libusb_submit_transfer sim_submit_transfer
#define libusb_cancel_transfer sim_cancel_transfer
#define libusb_handle_events_timeout_completed sim_handle_events_timeout_completed
#define libusb_endpoint_supports_raw_io sim_endpoint_supports_raw_io
#define libusb_endpoint_set_raw_io sim_endpoint_set_raw_io

#endif
