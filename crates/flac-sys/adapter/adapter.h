// SPDX-License-Identifier: AGPL-3.0-only

/* The connection between libFLAC and the Rust code. */

#ifndef OV_FLAC_ADAPTER_H
#define OV_FLAC_ADAPTER_H

#include <stddef.h>
#include <stdint.h>

typedef struct ov_flac ov_flac;

/* One decoded frame. */
typedef struct {
  const float *samples; /* Interleaved. Full scale is 1.0. */
  uint32_t length;      /* The number of samples of each channel */
  uint32_t channels;
  uint32_t sample_rate;
  uint32_t bits;
} ov_flac_block;

/* The version of libFLAC. */
const char *ov_flac_version(void);

/* Opens a decoder, or gives NULL. `info` contains the 34 bytes of the stream
   information, or is NULL. */
ov_flac *ov_flac_open(const uint8_t *info);

/* Decodes one full frame. `block` is valid until the next call. Gives 0 if it
   is successful. After an error, close the decoder. */
int ov_flac_decode(ov_flac *decoder, const uint8_t *frame, size_t size, ov_flac_block *block);

/* Closes the decoder. */
void ov_flac_close(ov_flac *decoder);

#endif
