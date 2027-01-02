// SPDX-License-Identifier: GPL-3.0-only

#include "pitch.h"

#include "au3-time-and-pitch/StaffPadTimeAndPitch.h"

#include <algorithm>
#include <array>
#include <cmath>

namespace {

constexpr size_t max_samples = 32 * 1024 * 1024;

class PlanarSource final : public TimeAndPitchSource {
public:
    PlanarSource(const float* left, const float* right, size_t frames,
                 unsigned int channels)
        : planes{left, right}, frames(frames), channels(channels)
    {}

    void Pull(float* const* buffers, size_t length) override
    {
        const auto copied = std::min(length, frames - cursor);
        for (unsigned int channel = 0; channel < channels; ++channel) {
            if (copied != 0) {
                std::copy_n(planes[channel] + cursor, copied, buffers[channel]);
            }
            std::fill_n(buffers[channel] + copied, length - copied, 0.0f);
        }
        cursor += copied;
    }

private:
    const std::array<const float*, 2> planes;
    const size_t frames;
    const unsigned int channels;
    size_t cursor = 0;
};

bool valid_plane_lengths(unsigned int channels, const void* left,
                         const void* right, size_t frames)
{
    return frames <= max_samples / channels
        && (frames == 0 || left != nullptr)
        && (channels == 1 ? right == nullptr : frames == 0 || right != nullptr);
}

} // namespace

int audacity_pitch(unsigned int rate, unsigned int channels, double stretch,
                   double cents, bool voice, const float* left,
                   const float* right, size_t input_frames, float* out_left,
                   float* out_right, size_t output_frames) noexcept
{
    if (rate < 1'000 || rate > 768'000 || channels < 1 || channels > 2
        || !(stretch >= 0.125 && stretch <= 8)
        || !(cents >= TimeAndPitchInterface::MinCents
             && cents <= TimeAndPitchInterface::MaxCents)
        || cents != std::trunc(cents)
        || !valid_plane_lengths(channels, left, right, input_frames)
        || !valid_plane_lengths(channels, out_left, out_right, output_frames)) {
        return 1;
    }
    if (output_frames == 0) {
        return 0;
    }
    try {
        const TimeAndPitchInterface::Parameters parameters{
            stretch, std::pow(2., cents / 1200.), voice};
        PlanarSource source(left, right, input_frames, channels);
        StaffPadTimeAndPitch engine(rate, channels, source, parameters);
        std::array<float*, 2> output{out_left, out_right};
        engine.GetSamples(output.data(), output_frames);
        return 0;
    } catch (...) {
        return 2;
    }
}
