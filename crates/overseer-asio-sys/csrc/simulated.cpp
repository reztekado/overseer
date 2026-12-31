// SPDX-License-Identifier: AGPL-3.0-only

// A simulated ASIO driver with known samples. Only the tests use it.

#include "simulated.h"

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <objbase.h>

#include <atomic>
#include <stdio.h>
#include <string.h>

#include "iasiodrv.h"

#include "create.h"

namespace {

const ASIOInt32 INPUTS = 3;
const ASIOInt32 FRAMES = 480;
const uint64_t EVENT_BLOCK = 20;
const wchar_t CLASS_TEXT[] = L"{6F766572-7365-6572-8001-000000000001}";

ovas_simulation settings;
// The driver can start only one time in the simulation of a removal.
bool gone = false;
std::atomic<int> open_drivers{0};

ASIOInt32 sample_size()
{
	switch (settings.format) {
	case ASIOSTInt16LSB: return 2;
	case ASIOSTInt24LSB: return 3;
	default: return 4;
	}
}

// The same function is in tests/asio.rs of overseer-sound.
void write_sample(uint8_t* to, uint64_t position, ASIOInt32 channel)
{
	uint32_t value = (uint32_t)(position * INPUTS + channel + 1) * 2654435769u;
	switch (settings.format) {
	case ASIOSTInt16LSB:
		value >>= 16;
		break;
	case ASIOSTInt24LSB:
		value >>= 8;
		break;
	case ASIOSTInt32LSB24:
		value = (uint32_t)((int32_t)value >> 8);
		break;
	case ASIOSTFloat32LSB: {
		float number = (float)((int32_t)value >> 8) / 8388608.0f;
		memcpy(&value, &number, 4);
		break;
	}
	default:
		break;
	}
	memcpy(to, &value, sample_size());
}

class Simulated : public IASIO {
public:
	void open()
	{
		open_drivers.fetch_add(1);
		rate = 44100;
	}

	HRESULT STDMETHODCALLTYPE QueryInterface(REFIID, void**) override { return E_NOINTERFACE; }
	ULONG STDMETHODCALLTYPE AddRef() override { return 1; }
	ULONG STDMETHODCALLTYPE Release() override
	{
		open_drivers.fetch_sub(1);
		return 0;
	}

	ASIOBool init(void*) override { return gone || settings.refuse ? ASIOFalse : ASIOTrue; }
	void getDriverName(char* name) override { strcpy(name, "Simulated"); }
	ASIOInt32 getDriverVersion() override { return 1; }
	void getErrorMessage(char* text) override { strcpy(text, "The simulated card is not there"); }

	ASIOError start() override
	{
		stopping.store(false);
		position = 0;
		block = 0;
		thread = CreateThread(nullptr, 0, run, this, 0, nullptr);
		return thread != nullptr ? ASE_OK : ASE_HWMalfunction;
	}
	ASIOError stop() override
	{
		if (thread == nullptr)
			return ASE_OK;
		stopping.store(true);
		WaitForSingleObject(thread, INFINITE);
		CloseHandle(thread);
		thread = nullptr;
		return ASE_OK;
	}

	ASIOError getChannels(ASIOInt32* inputs, ASIOInt32* outputs) override
	{
		*inputs = INPUTS;
		*outputs = 0;
		return ASE_OK;
	}
	ASIOError getLatencies(ASIOInt32*, ASIOInt32*) override { return ASE_NotPresent; }
	ASIOError getBufferSize(ASIOInt32* smallest, ASIOInt32* largest, ASIOInt32* preferred,
	                        ASIOInt32* step) override
	{
		*smallest = *largest = *preferred = FRAMES;
		*step = 0;
		return ASE_OK;
	}
	ASIOError canSampleRate(ASIOSampleRate asked) override
	{
		return asked == 48000 || asked == 192000 ? ASE_OK : ASE_NoClock;
	}
	ASIOError getSampleRate(ASIOSampleRate* now) override
	{
		*now = rate;
		return ASE_OK;
	}
	ASIOError setSampleRate(ASIOSampleRate asked) override
	{
		if (canSampleRate(asked) != ASE_OK)
			return ASE_NoClock;
		rate = asked;
		return ASE_OK;
	}
	ASIOError getClockSources(ASIOClockSource*, ASIOInt32*) override { return ASE_NotPresent; }
	ASIOError setClockSource(ASIOInt32) override { return ASE_NotPresent; }
	ASIOError getSamplePosition(ASIOSamples* samples, ASIOTimeStamp* time) override
	{
		if (settings.no_position)
			return ASE_SPNotAdvancing;
		samples->hi = (ASIOUInt32)(position >> 32);
		samples->lo = (ASIOUInt32)position;
		uint64_t time_ns = position * 1000000000 / (uint64_t)rate;
		time->hi = (ASIOUInt32)(time_ns >> 32);
		time->lo = (ASIOUInt32)time_ns;
		return ASE_OK;
	}
	ASIOError getChannelInfo(ASIOChannelInfo* info) override
	{
		info->type = settings.format;
		return ASE_OK;
	}
	ASIOError createBuffers(ASIOBufferInfo* infos, ASIOInt32 count, ASIOInt32 frames,
	                        ASIOCallbacks* functions) override
	{
		if (count != INPUTS || frames != FRAMES)
			return ASE_InvalidMode;
		for (ASIOInt32 input = 0; input < INPUTS; input++) {
			infos[input].buffers[0] = memory[0][input];
			infos[input].buffers[1] = memory[1][input];
		}
		callbacks = functions;
		with_time = !settings.old_function &&
		            callbacks->asioMessage(kAsioSupportsTimeInfo, 0, nullptr, nullptr) == 1;
		return ASE_OK;
	}
	ASIOError disposeBuffers() override { return stop(); }
	ASIOError controlPanel() override { return ASE_NotPresent; }
	ASIOError future(ASIOInt32, void*) override { return ASE_InvalidParameter; }
	ASIOError outputReady() override { return ASE_NotPresent; }

private:
	static DWORD WINAPI run(void* self)
	{
		static_cast<Simulated*>(self)->run();
		return 0;
	}

	void run()
	{
		while (!stopping.load()) {
			if (block == EVENT_BLOCK)
				event();
			int index = (int)(block & 1);
			for (ASIOInt32 input = 0; input < INPUTS; input++)
				for (ASIOInt32 frame = 0; frame < FRAMES; frame++)
					write_sample(memory[index][input] + frame * sample_size(), position + frame,
					             input);
			if (with_time)
				give_with_time(index);
			else
				callbacks->bufferSwitch(index, ASIOFalse);
			position += FRAMES;
			block++;
			// This is faster than a real card.
			Sleep(1);
		}
	}

	void give_with_time(int index)
	{
		ASIOTime time = {};
		AsioTimeInfo& info = time.timeInfo;
		info.sampleRate = rate;
		info.flags = kSampleRateValid;
		if (getSamplePosition(&info.samplePosition, &info.systemTime) == ASE_OK)
			info.flags |= kSamplePositionValid | kSystemTimeValid;
		callbacks->bufferSwitchTimeInfo(&time, index, ASIOFalse);
	}

	void event()
	{
		switch (settings.event) {
		case OVAS_EVENT_JUMP:
			position += 100;
			callbacks->asioMessage(kAsioOverload, 0, nullptr, nullptr);
			break;
		case OVAS_EVENT_OVERLOAD:
			callbacks->asioMessage(kAsioOverload, 0, nullptr, nullptr);
			break;
		case OVAS_EVENT_REMOVAL:
			gone = true;
			callbacks->asioMessage(kAsioResetRequest, 0, nullptr, nullptr);
			break;
		case OVAS_EVENT_RESET:
			settings.event = OVAS_EVENT_NONE;
			callbacks->asioMessage(kAsioResetRequest, 0, nullptr, nullptr);
			break;
		case OVAS_EVENT_RATE:
			rate = 44100;
			callbacks->sampleRateDidChange(rate);
			break;
		default:
			break;
		}
	}

	HANDLE thread = nullptr;
	std::atomic<bool> stopping{false};
	double rate = 44100;
	uint64_t position = 0;
	uint64_t block = 0;
	bool with_time = false;
	ASIOCallbacks* callbacks = nullptr;
	uint8_t memory[2][INPUTS][FRAMES * 4] = {};
};

Simulated driver;

HRESULT create_simulated(REFCLSID, void** result)
{
	driver.open();
	*result = static_cast<IASIO*>(&driver);
	return S_OK;
}

void key_name(wchar_t* name, size_t size)
{
	_snwprintf(name, size, L"Software\\overseer-test-%lu", GetCurrentProcessId());
}

} // namespace

int ovas_simulated_start(void)
{
	// The adapter then reads this key in place of HKEY_LOCAL_MACHINE.
	wchar_t name[64];
	key_name(name, 64);
	HKEY root;
	if (RegCreateKeyExW(HKEY_CURRENT_USER, name, 0, nullptr, REG_OPTION_VOLATILE, KEY_ALL_ACCESS,
	                    nullptr, &root, nullptr) != ERROR_SUCCESS)
		return 0;
	HKEY key;
	LSTATUS result = RegCreateKeyExW(root, L"SOFTWARE\\ASIO\\Simulated \x00E7", 0, nullptr,
	                                 REG_OPTION_VOLATILE, KEY_ALL_ACCESS, nullptr, &key, nullptr);
	if (result == ERROR_SUCCESS) {
		result = RegSetValueExW(key, L"CLSID", 0, REG_SZ, (const BYTE*)CLASS_TEXT,
		                        sizeof(CLASS_TEXT));
		RegCloseKey(key);
	}
	if (result == ERROR_SUCCESS)
		result = RegOverridePredefKey(HKEY_LOCAL_MACHINE, root);
	RegCloseKey(root);
	ovas_create = create_simulated;
	return result == ERROR_SUCCESS;
}

void ovas_simulated_set(const ovas_simulation* simulation)
{
	settings = *simulation;
	gone = false;
}

int ovas_simulated_open_drivers(void)
{
	return open_drivers.load();
}

void ovas_simulated_stop(void)
{
	RegOverridePredefKey(HKEY_LOCAL_MACHINE, nullptr);
	wchar_t name[64];
	key_name(name, 64);
	RegDeleteTreeW(HKEY_CURRENT_USER, name);
}
