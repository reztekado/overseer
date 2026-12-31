// SPDX-License-Identifier: AGPL-3.0-only

#include "adapter.h"

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <objbase.h>

#include <atomic>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "iasiodrv.h"

#include "create.h"

namespace {

const wchar_t DRIVERS_KEY[] = L"SOFTWARE\\ASIO";

// The state of the driver of this process. It is never released, because a
// defective driver can call our functions at a wrong time.
struct State {
	std::atomic<bool> open{false};
	IASIO* driver = nullptr;
	uint32_t inputs = 0;

	// The driver must keep the pointer to this value.
	ASIOCallbacks callbacks = {};
	ASIOBufferInfo buffers[OVAS_MAX_CHANNELS] = {};
	bool has_buffers = false;
	uint32_t frames = 0;
	uint32_t sample_size = 0;
	uint8_t* interleaved = nullptr;
	ovas_process_fn process = nullptr;
	void* user = nullptr;
	double rate = 0;

	// Our functions can use the values above only while this is true.
	std::atomic<bool> running{false};
	// A function of the audio thread operates now.
	std::atomic<bool> busy{false};
	std::atomic<bool> lost{false};
	std::atomic<int> requests{0};
	std::atomic<double> new_rate{0};
};

State state;

void set_message(char* message, const char* text)
{
	snprintf(message, OVAS_MESSAGE_SIZE, "%s", text);
}

// The text of the driver, or our own text if the driver gives none.
void set_driver_message(char* message, const char* what, ASIOError error)
{
	// Some drivers write more bytes than the interface permits.
	char text[1024] = {};
	state.driver->getErrorMessage(text);
	text[kASIOErrorMessageLength - 1] = 0;
	if (text[0] != 0)
		snprintf(message, OVAS_MESSAGE_SIZE, "%s: %s (error %d)", what, text, (int)error);
	else
		snprintf(message, OVAS_MESSAGE_SIZE, "%s (error %d)", what, (int)error);
}

uint64_t join(uint32_t high, uint32_t low)
{
	return ((uint64_t)high << 32) | low;
}

// The driver can measure its own rate, so a small difference is usual.
bool is_other_rate(double rate)
{
	double difference = rate - state.rate;
	double limit = state.rate * 0.001;
	return difference > limit || difference < -limit;
}

void report_rate(double rate)
{
	if (is_other_rate(rate)) {
		state.new_rate.store(rate);
		state.requests.fetch_or(OVAS_RATE);
	}
}

template <uint32_t SIZE>
void interleave(int index)
{
	const uint32_t inputs = state.inputs;
	for (uint32_t channel = 0; channel < inputs; channel++) {
		const uint8_t* from = (const uint8_t*)state.buffers[channel].buffers[index];
		uint8_t* to = state.interleaved + channel * SIZE;
		for (uint32_t frame = 0; frame < state.frames; frame++) {
			memcpy(to, from, SIZE);
			from += SIZE;
			to += inputs * SIZE;
		}
	}
}

void give_block(int index, ovas_block* block)
{
	// After a change of the rate, the samples have no use.
	if ((state.requests.load() & OVAS_RATE) != 0)
		return;
	block->lost = state.lost.exchange(false);
	switch (state.sample_size) {
	case 2: interleave<2>(index); break;
	case 3: interleave<3>(index); break;
	default: interleave<4>(index); break;
	}
	size_t size = (size_t)state.frames * state.inputs * state.sample_size;
	state.process(state.user, block, state.interleaved, size);
}

// Makes sure that ovas_stop waits for the end of a block.
class Block_guard {
public:
	Block_guard()
	{
		entered = !state.busy.exchange(true);
		active = entered && state.running.load();
		// A driver must not start a block before the end of the last one.
		if (!entered)
			state.lost.store(true);
	}
	~Block_guard()
	{
		if (entered)
			state.busy.store(false);
	}
	bool active;

private:
	bool entered;
};

ASIOTime* on_block_with_time(ASIOTime* time, ASIOInt32 index, ASIOBool)
{
	Block_guard guard;
	if (!guard.active || index < 0 || index > 1)
		return nullptr;
	ovas_block block = {};
	if (time != nullptr) {
		const AsioTimeInfo& info = time->timeInfo;
		if (info.flags & kSampleRateValid)
			report_rate(info.sampleRate);
		block.position = join(info.samplePosition.hi, info.samplePosition.lo);
		block.has_position = (info.flags & kSamplePositionValid) != 0;
		block.time_ns = join(info.systemTime.hi, info.systemTime.lo);
		block.has_time = (info.flags & kSystemTimeValid) != 0;
	}
	give_block(index, &block);
	return nullptr;
}

void on_block(ASIOInt32 index, ASIOBool)
{
	Block_guard guard;
	if (!guard.active || index < 0 || index > 1)
		return;
	ovas_block block = {};
	ASIOSamples position = {};
	ASIOTimeStamp time = {};
	if (state.driver->getSamplePosition(&position, &time) == ASE_OK) {
		block.position = join(position.hi, position.lo);
		block.time_ns = join(time.hi, time.lo);
		block.has_position = 1;
		block.has_time = 1;
	}
	give_block(index, &block);
}

void on_rate(ASIOSampleRate rate)
{
	if (state.running.load())
		report_rate(rate);
}

ASIOInt32 on_message(ASIOInt32 selector, ASIOInt32 value, void*, double*)
{
	switch (selector) {
	case kAsioSelectorSupported:
		switch (value) {
		case kAsioEngineVersion:
		case kAsioResetRequest:
		case kAsioResyncRequest:
		case kAsioLatenciesChanged:
		case kAsioSupportsTimeInfo:
		case kAsioOverload:
			return 1;
		default:
			return 0;
		}
	case kAsioEngineVersion:
		return 2;
	case kAsioResetRequest:
	case kAsioResyncRequest:
		if (state.running.load())
			state.requests.fetch_or(OVAS_RESET);
		return 1;
	case kAsioOverload:
		if (state.running.load())
			state.lost.store(true);
		return 1;
	case kAsioLatenciesChanged:
	case kAsioSupportsTimeInfo:
		return 1;
	default:
		return 0;
	}
}

bool find_class(const char* name, CLSID* id)
{
	wchar_t wide[OVAS_NAME_SIZE];
	if (MultiByteToWideChar(CP_UTF8, 0, name, -1, wide, OVAS_NAME_SIZE) == 0)
		return false;
	HKEY drivers;
	if (RegOpenKeyExW(HKEY_LOCAL_MACHINE, DRIVERS_KEY, 0, KEY_READ, &drivers) != ERROR_SUCCESS)
		return false;
	wchar_t text[64] = {};
	DWORD size = sizeof(text);
	LSTATUS result = RegGetValueW(drivers, wide, L"CLSID", RRF_RT_REG_SZ, nullptr, text, &size);
	RegCloseKey(drivers);
	return result == ERROR_SUCCESS && CLSIDFromString(text, id) == S_OK;
}

HRESULT create_with_com(REFCLSID id, void** driver)
{
	// An ASIO driver uses its class number also as the interface number.
	return CoCreateInstance(id, nullptr, CLSCTX_INPROC_SERVER, id, driver);
}

bool read_info(ovas_info* info, char* message)
{
	ASIOInt32 inputs = 0;
	ASIOInt32 outputs = 0;
	ASIOError error = state.driver->getChannels(&inputs, &outputs);
	if (error != ASE_OK) {
		set_driver_message(message, "The driver gives no number of channels", error);
		return false;
	}
	if (inputs < 0)
		inputs = 0;
	if (inputs > OVAS_MAX_CHANNELS)
		inputs = OVAS_MAX_CHANNELS;
	state.inputs = (uint32_t)inputs;
	info->inputs = state.inputs;
	info->format = -1;
	for (ASIOInt32 channel = 0; channel < inputs; channel++) {
		ASIOChannelInfo input = {};
		input.channel = channel;
		input.isInput = ASIOTrue;
		error = state.driver->getChannelInfo(&input);
		if (error != ASE_OK) {
			set_driver_message(message, "The driver gives no format", error);
			return false;
		}
		if (channel == 0)
			info->format = input.type;
		else if (info->format != input.type)
			info->format = -1;
	}
	return true;
}

bool prepare(char* message)
{
	ASIOSampleRate rate = 0;
	ASIOError error = state.driver->getSampleRate(&rate);
	// Some drivers stop and start their hardware for this function.
	if (error != ASE_OK || rate != state.rate) {
		error = state.driver->setSampleRate(state.rate);
		if (error != ASE_OK) {
			set_driver_message(message, "The driver did not accept the rate", error);
			return false;
		}
		error = state.driver->getSampleRate(&rate);
	}
	if (error != ASE_OK || is_other_rate(rate)) {
		set_driver_message(message, "The driver did not change to the rate", error);
		return false;
	}

	ASIOInt32 smallest = 0, largest = 0, preferred = 0, step = 0;
	error = state.driver->getBufferSize(&smallest, &largest, &preferred, &step);
	if (error != ASE_OK || preferred <= 0) {
		set_driver_message(message, "The driver gives no buffer size", error);
		return false;
	}
	state.frames = (uint32_t)preferred;
	state.interleaved =
		(uint8_t*)calloc((size_t)state.frames * state.inputs, state.sample_size);
	if (state.interleaved == nullptr) {
		set_message(message, "The computer has not sufficient memory");
		return false;
	}
	for (uint32_t channel = 0; channel < state.inputs; channel++)
		state.buffers[channel] = {ASIOTrue, (ASIOInt32)channel, {nullptr, nullptr}};
	state.callbacks.bufferSwitch = on_block;
	state.callbacks.bufferSwitchTimeInfo = on_block_with_time;
	state.callbacks.sampleRateDidChange = on_rate;
	state.callbacks.asioMessage = on_message;
	error = state.driver->createBuffers(state.buffers, (ASIOInt32)state.inputs, preferred,
	                                    &state.callbacks);
	if (error != ASE_OK) {
		set_driver_message(message, "The driver did not prepare the inputs", error);
		return false;
	}
	state.has_buffers = true;
	for (uint32_t channel = 0; channel < state.inputs; channel++) {
		if (state.buffers[channel].buffers[0] == nullptr ||
		    state.buffers[channel].buffers[1] == nullptr) {
			set_message(message, "The driver gave no memory for an input");
			return false;
		}
	}
	return true;
}

} // namespace

ovas_create_fn ovas_create = create_with_com;

void ovas_drivers(ovas_found_fn found, void* user)
{
	HKEY drivers;
	if (RegOpenKeyExW(HKEY_LOCAL_MACHINE, DRIVERS_KEY, 0, KEY_READ, &drivers) != ERROR_SUCCESS)
		return;
	for (DWORD number = 0;; number++) {
		wchar_t wide[OVAS_NAME_SIZE];
		DWORD length = OVAS_NAME_SIZE;
		LSTATUS result = RegEnumKeyExW(drivers, number, wide, &length, nullptr, nullptr, nullptr,
		                               nullptr);
		if (result == ERROR_MORE_DATA)
			continue;
		if (result != ERROR_SUCCESS)
			break;
		char name[OVAS_NAME_SIZE * 3];
		if (WideCharToMultiByte(CP_UTF8, 0, wide, -1, name, sizeof(name), nullptr, nullptr) != 0)
			found(user, name);
	}
	RegCloseKey(drivers);
}

int ovas_open(const char* name, ovas_info* info, char* message)
{
	CLSID id;
	if (!find_class(name, &id))
		return OVAS_NO_DRIVER;
	if (state.open.exchange(true))
		return OVAS_BUSY;
	// ASIO drivers expect a thread with this setting.
	HRESULT result = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
	if (FAILED(result)) {
		snprintf(message, OVAS_MESSAGE_SIZE, "Windows did not prepare the thread (error 0x%08lX)",
		         (unsigned long)result);
		state.open.store(false);
		return OVAS_FAILED;
	}
	void* driver = nullptr;
	result = ovas_create(id, &driver);
	if (FAILED(result) || driver == nullptr) {
		snprintf(message, OVAS_MESSAGE_SIZE, "Windows cannot open the driver (error 0x%08lX)",
		         (unsigned long)result);
		state.driver = nullptr;
		ovas_close();
		return OVAS_FAILED;
	}
	state.driver = (IASIO*)driver;
	if (state.driver->init(GetDesktopWindow()) != ASIOTrue) {
		set_driver_message(message, "The driver did not start", ASE_NotPresent);
		ovas_close();
		return OVAS_FAILED;
	}
	if (!read_info(info, message)) {
		ovas_close();
		return OVAS_FAILED;
	}
	return OVAS_OK;
}

int ovas_has_rate(double rate)
{
	return state.driver->canSampleRate(rate) == ASE_OK;
}

int ovas_start(double rate, uint32_t sample_size, ovas_process_fn process, void* user,
               char* message)
{
	state.rate = rate;
	state.sample_size = sample_size;
	state.process = process;
	state.user = user;
	if (!prepare(message)) {
		ovas_stop();
		return OVAS_FAILED;
	}
	// Requests from the time before the start have no effect.
	state.requests.store(0);
	state.lost.store(false);
	state.running.store(true);
	ASIOError error = state.driver->start();
	if (error != ASE_OK) {
		set_driver_message(message, "The driver did not start the recording", error);
		ovas_stop();
		return OVAS_FAILED;
	}
	return OVAS_OK;
}

int ovas_poll(double* rate)
{
	MSG message;
	while (PeekMessageW(&message, nullptr, 0, 0, PM_REMOVE)) {
		TranslateMessage(&message);
		DispatchMessageW(&message);
	}
	// The change of the rate stays, so that there are no more samples.
	int requests = state.requests.fetch_and(OVAS_RATE);
	*rate = state.new_rate.load();
	return requests;
}

void ovas_stop(void)
{
	bool was_running = state.running.exchange(false);
	// The driver can be in our function now.
	while (state.busy.load())
		Sleep(1);
	if (was_running)
		state.driver->stop();
	if (state.has_buffers)
		state.driver->disposeBuffers();
	state.has_buffers = false;
	free(state.interleaved);
	state.interleaved = nullptr;
}

void ovas_close(void)
{
	if (state.driver != nullptr)
		state.driver->Release();
	state.driver = nullptr;
	CoUninitialize();
	state.open.store(false);
}
