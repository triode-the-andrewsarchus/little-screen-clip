// SPDX-License-Identifier: GPL-3.0-only

#pragma once

#include <stddef.h>

// Frames are planar f32 at the clip's own rate. Pass only visible PCM starting
// at the Audacity clip or seek boundary. The source feeds silence after input.
// A call makes one fresh DSP instance and writes exactly output_frames frames.
//
// Callers provide disjoint input and output planes of the indicated lengths.
// Input samples must be finite. Either length may be zero, in which case the
// corresponding pointers may be null. Mono always uses null right pointers.
//
// Limits: 1,000 through 768,000 Hz, one or two channels, time ratio 0.125
// through 8, and whole cents from -1,200 through +1,200. Each of the input and
// output buffers may contain at most 32 Mi samples across all channels.
//
// Returns 0 on success, 1 for invalid parameters, 2 for a native exception.
// On failure the caller discards the output.
extern "C" int audacity_pitch(unsigned int rate, unsigned int channels,
                              double stretch, double cents, bool voice,
                              const float* left, const float* right,
                              size_t input_frames, float* out_left,
                              float* out_right, size_t output_frames) noexcept;
