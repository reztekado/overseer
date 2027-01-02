// SPDX-License-Identifier: AGPL-3.0-only

/* The connection between libFLAC and the Rust code.
 *
 * libFLAC reads a file and searches for the frames itself. If a frame is
 * missing, it can add silence. Here, each call gives it one full frame, so that
 * overseer knows the result of each one. */

#include "adapter.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

#include "FLAC/stream_decoder.h"

struct ov_flac {
  FLAC__StreamDecoder *library;
  const uint8_t *data;
  size_t size;
  float *samples;
  size_t capacity;
  ov_flac_block block;
  unsigned blocks; /* The number of blocks in this call */
  int error;
};

const char *ov_flac_version(void) { return FLAC__VERSION_STRING; }

static FLAC__StreamDecoderReadStatus on_read(const FLAC__StreamDecoder *library,
                                             FLAC__byte buffer[], size_t *bytes, void *data) {
  ov_flac *decoder = data;
  (void)library;
  if (*bytes > decoder->size)
    *bytes = decoder->size;
  if (*bytes == 0)
    return FLAC__STREAM_DECODER_READ_STATUS_END_OF_STREAM;
  memcpy(buffer, decoder->data, *bytes);
  decoder->data += *bytes;
  decoder->size -= *bytes;
  return FLAC__STREAM_DECODER_READ_STATUS_CONTINUE;
}

static FLAC__StreamDecoderWriteStatus on_write(const FLAC__StreamDecoder *library,
                                               const FLAC__Frame *frame,
                                               const FLAC__int32 *const buffer[], void *data) {
  ov_flac *decoder = data;
  const uint32_t length = frame->header.blocksize, channels = frame->header.channels;
  const size_t count = (size_t)length * channels;
  /* All samples with 24 bits or less stay exact. */
  const float scale = ldexpf(1.0f, 1 - (int)frame->header.bits_per_sample);
  uint32_t channel, i;
  (void)library;
  if (count > decoder->capacity) {
    float *samples = realloc(decoder->samples, count * sizeof(float));
    if (samples == NULL)
      return FLAC__STREAM_DECODER_WRITE_STATUS_ABORT;
    decoder->samples = samples;
    decoder->capacity = count;
  }
  for (channel = 0; channel < channels; channel++) {
    const FLAC__int32 *from = buffer[channel];
    float *to = decoder->samples + channel;
    for (i = 0; i < length; i++)
      to[(size_t)i * channels] = (float)from[i] * scale;
  }
  decoder->block.samples = decoder->samples;
  decoder->block.length = length;
  decoder->block.channels = channels;
  decoder->block.sample_rate = frame->header.sample_rate;
  decoder->block.bits = frame->header.bits_per_sample;
  decoder->blocks++;
  return FLAC__STREAM_DECODER_WRITE_STATUS_CONTINUE;
}

static void on_error(const FLAC__StreamDecoder *library, FLAC__StreamDecoderErrorStatus status,
                     void *data) {
  (void)library, (void)status;
  ((ov_flac *)data)->error = 1;
}

ov_flac *ov_flac_open(const uint8_t *info) {
  /* The marker, and a header for the last block of metadata with 34 bytes. */
  uint8_t start[8 + 34] = {'f', 'L', 'a', 'C', 0x80, 0, 0, 34};
  ov_flac *decoder = calloc(1, sizeof(*decoder));
  if (decoder == NULL)
    return NULL;
  decoder->library = FLAC__stream_decoder_new();
  if (decoder->library == NULL ||
      FLAC__stream_decoder_init_stream(decoder->library, on_read, NULL, NULL, NULL, NULL, on_write,
                                       NULL, on_error,
                                       decoder) != FLAC__STREAM_DECODER_INIT_STATUS_OK) {
    ov_flac_close(decoder);
    return NULL;
  }
  if (info != NULL) {
    memcpy(start + 8, info, 34);
    decoder->data = start;
    decoder->size = sizeof(start);
    if (!FLAC__stream_decoder_process_until_end_of_metadata(decoder->library) || decoder->error) {
      ov_flac_close(decoder);
      return NULL;
    }
  }
  decoder->data = NULL;
  decoder->size = 0;
  return decoder;
}

int ov_flac_decode(ov_flac *decoder, const uint8_t *frame, size_t size, ov_flac_block *block) {
  decoder->blocks = 0;
  decoder->error = 0;
  /* Without this, libFLAC could add silence. It also removes the end of stream
     state. */
  if (!FLAC__stream_decoder_flush(decoder->library))
    return 1;
  decoder->data = frame;
  decoder->size = size;
  if (!FLAC__stream_decoder_process_single(decoder->library))
    decoder->error = 1;
  decoder->data = NULL;
  if (decoder->error || decoder->blocks != 1 || decoder->size != 0 ||
      FLAC__stream_decoder_get_state(decoder->library) !=
          FLAC__STREAM_DECODER_SEARCH_FOR_FRAME_SYNC)
    return 1;
  *block = decoder->block;
  return 0;
}

void ov_flac_close(ov_flac *decoder) {
  if (decoder == NULL)
    return;
  if (decoder->library != NULL)
    FLAC__stream_decoder_delete(decoder->library);
  free(decoder->samples);
  free(decoder);
}
