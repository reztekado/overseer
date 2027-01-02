// SPDX-License-Identifier: AGPL-3.0-only

/* The connection between mpg123 and the Rust code. */

#ifndef OV_MPG123_ADAPTER_H
#define OV_MPG123_ADAPTER_H

#include <stddef.h>

typedef struct mpg123_handle_struct mpg123_handle;

/* The version of mpg123. */
const char *ov_mpg123_version(void);

/* Opens a decoder, or gives NULL. */
mpg123_handle *ov_mpg123_open(void);

/* Removes all that the decoder knows from the frames before. Gives 0 if it is
   successful. */
int ov_mpg123_reset(mpg123_handle *decoder);

/* Decodes one full frame, with its header. `*samples` then contains `*count`
   interleaved values, until the next call. If the data is damaged, there are
   fewer values than the frame must have. Gives 0 if it is successful. */
int ov_mpg123_decode(mpg123_handle *decoder, const unsigned char *frame, size_t size,
                     const float **samples, size_t *count);

/* Closes the decoder. */
void ov_mpg123_close(mpg123_handle *decoder);

#endif
