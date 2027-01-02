// SPDX-License-Identifier: AGPL-3.0-only

/* The options of mpg123. The file native/mpg123.md gives the reasons. */

#ifndef OV_MPG123_CONFIG_H
#define OV_MPG123_CONFIG_H

/* Only the C version, with 32-bit floating point numbers. */
#define OPT_GENERIC 1
#define REAL_IS_FLOAT 1
#define IEEE_FLOAT 1
#define USE_NEW_HUFFTABLE 1

/* No access to files, and no messages. */
#define PORTABLE_API 1
#define NO_ERRORMSG 1
#define NO_ERETURN 1
#define NO_WARNING 1

/* The parts that overseer does not use. */
#define NO_8BIT 1
#define NO_16BIT 1
#define NO_32BIT 1
#define NO_DOWNSAMPLE 1
#define NO_EQUALIZER 1
#define NO_ICY 1
#define NO_ID3V2 1
#define NO_LAYER1 1
#define NO_LAYER2 1
#define NO_MOREINFO 1
#define NO_NTOM 1
#define NO_STRING 1

#define HAVE_ATOLL 1
#define HAVE_INTTYPES_H 1
#define HAVE_LIMITS_H 1
#define HAVE_STDINT_H 1
#define HAVE_STRERROR 1
#define HAVE_SYS_STAT_H 1
#define HAVE_SYS_TYPES_H 1
#ifdef _WIN32
#define strcasecmp _stricmp
#define strncasecmp _strnicmp
#else
#define HAVE_STRINGS_H 1
#define HAVE_STRTOK_R 1
#define HAVE_UNISTD_H 1
#endif

#endif
