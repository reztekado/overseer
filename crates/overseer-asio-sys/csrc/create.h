// SPDX-License-Identifier: AGPL-3.0-only

// The function that opens a driver. Only the simulated driver changes it.

#pragma once

typedef HRESULT (*ovas_create_fn)(REFCLSID id, void** driver);
extern ovas_create_fn ovas_create;
