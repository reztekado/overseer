// SPDX-License-Identifier: AGPL-3.0-only

/* The connection between mpg123 and the Rust code.
 *
 * The functions that mpg123 publishes fill a damaged frame with zeros, and do
 * not tell it. Thus this file starts the decoder of the frame itself, and
 * counts the values. For this, it uses the internal header files of mpg123. */

#include "mpg123lib_intern.h"

#include "frame.h"

#include "adapter.h"
#include "lfs_wrap.h"
#include "version.h"

/* mpg123 does not search: each call gives it one full frame. */
#define FLAGS                                                                  \
  (MPG123_QUIET | MPG123_FORCE_FLOAT | MPG123_IGNORE_INFOFRAME |               \
   MPG123_NO_READAHEAD | MPG123_NO_RESYNC)

const char *ov_mpg123_version(void) { return MPG123_VERSION; }

mpg123_handle *ov_mpg123_open(void) {
  mpg123_handle *decoder = mpg123_new("generic", NULL);
  if (decoder == NULL)
    return NULL;
  /* No level change: not from the data of the stream, and not from us. */
  if (mpg123_param2(decoder, MPG123_FLAGS, FLAGS, 0.0) != MPG123_OK ||
      mpg123_param2(decoder, MPG123_RVA, MPG123_RVA_OFF, 0.0) != MPG123_OK ||
      mpg123_open_feed(decoder) != MPG123_OK) {
    mpg123_delete(decoder);
    return NULL;
  }
  return decoder;
}

int ov_mpg123_reset(mpg123_handle *decoder) {
  return mpg123_open_feed(decoder) != MPG123_OK;
}

int ov_mpg123_decode(mpg123_handle *decoder, const unsigned char *frame, size_t size,
                     const float **samples, size_t *count) {
  int status;
  *samples = NULL;
  *count = 0;
  if (size < 4 || size > MAXFRAMESIZE)
    return 1;
  if ((frame[2] & 0xf0) == 0) {
    /* A free format header does not contain the size. */
    decoder->hdr.freeformat_framesize = (int)size - 4 - ((frame[2] >> 1) & 1);
  }
  if (mpg123_feed(decoder, frame, size) != MPG123_OK)
    return 1;
  status = mpg123_framebyframe_next(decoder);
  if ((status != MPG123_OK && status != MPG123_NEW_FORMAT) ||
      !decoder->to_decode || decoder->do_layer == NULL ||
      !(decoder->state_flags & FRAME_DECODER_LIVE) ||
      decoder->buffer.size < decoder->outblock)
    return 1;
  decoder->buffer.fill = 0;
  (decoder->do_layer)(decoder);
  decoder->to_decode = decoder->to_ignore = FALSE;
  *samples = (const float *)decoder->buffer.data;
  *count = decoder->buffer.fill / sizeof(float);
  return 0;
}

void ov_mpg123_close(mpg123_handle *decoder) { mpg123_delete(decoder); }

/* mpg123 calls this function to open a file. overseer never does this, so that
 * the file with the original function is not a part of overseer. */
int INT123_wrap_open(mpg123_handle *decoder, void *handle, const char *path, int file,
                     long timeout, int quiet) {
  (void)decoder, (void)handle, (void)path, (void)file, (void)timeout, (void)quiet;
  return -1; /* An error */
}
