#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Each call owns one offline CLAP instance in an isolated worker. Input and
// output are separate interleaved float buffers. Source coordinates start at
// trim_start and song coordinates start at timeline_start_frame. Archive data
// is opaque. Set *archive_out_size to capacity and pass null/zero archive_in
// for a fresh document. On an error the worker must discard partial output.
int clip_ara_render(const char *plugin_path, const float *interleaved_input,
                    uint32_t sample_rate, uint32_t channels, uint32_t frames,
                    uint32_t trim_start, uint32_t render_frames, int64_t timeline_start_frame,
                    double bpm, float *interleaved_output, const uint8_t *archive_in,
                    uint32_t archive_in_size, uint8_t *archive_out, uint32_t *archive_out_size,
                    char *error, uint32_t error_capacity);

#ifdef __cplusplus
}
#endif
