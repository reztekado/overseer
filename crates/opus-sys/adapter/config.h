// SPDX-License-Identifier: AGPL-3.0-only

/* The options of libopus. The file native/opus.md gives the reasons. */

#ifndef OV_OPUS_CONFIG_H
#define OV_OPUS_CONFIG_H

#define OPUS_BUILD 1
#define PACKAGE_VERSION "1.6.1"

/* Examines the limits of the data also in the final program. */
#define ENABLE_HARDENING 1

/* Where the library keeps short data. Visual Studio has no VAR_ARRAYS. */
#ifdef _MSC_VER
#define USE_ALLOCA 1
#else
#define VAR_ARRAYS 1
#endif

#define HAVE_LRINT 1
#define HAVE_LRINTF 1
#define HAVE_STDINT_H 1

#endif
