// SPDX-License-Identifier: AGPL-3.0-only

/* The options of libFLAC. The file native/flac.md gives the reasons. */

#ifndef OV_FLAC_CONFIG_H
#define OV_FLAC_CONFIG_H

#define PACKAGE_VERSION "1.5.0"

/* No Ogg library. overseer reads Ogg itself. */
#define FLAC__HAS_OGG 0
#define OGG_FOUND 0

/* Only the C version. Its samples are exact. */
#define FLAC__NO_ASM 1

#define CPU_IS_BIG_ENDIAN 0
#define CPU_IS_LITTLE_ENDIAN 1
#define WORDS_BIGENDIAN 0
#define ENABLE_64_BIT_WORDS 1

#define HAVE_INTTYPES_H 1
#define HAVE_STDINT_H 1
#define HAVE_LROUND 1
#ifndef _MSC_VER
#define HAVE_BSWAP16 1
#define HAVE_BSWAP32 1
#define HAVE_FSEEKO 1
#endif

/* Files can be larger than 2 GB. */
#define _FILE_OFFSET_BITS 64

#endif
