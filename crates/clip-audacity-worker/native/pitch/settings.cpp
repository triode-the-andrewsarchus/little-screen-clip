// SPDX-License-Identifier: GPL-3.0-only

#include "au3-time-and-pitch/TimeAndPitchExperimentalSettings.h"

// Audacity disables these preference overrides by default. Keep the worker
// independent of the application configuration and wxWidgets.
std::string TimeAndPitchExperimentalSettings::GetLogDir()
{
    return {};
}

std::optional<int> TimeAndPitchExperimentalSettings::GetLogSample(int)
{
    return {};
}

std::optional<double> TimeAndPitchExperimentalSettings::GetCutoffQuefrencyOverride()
{
    return {};
}

std::optional<int> TimeAndPitchExperimentalSettings::GetFftSizeOverride()
{
    return {};
}

std::optional<bool> TimeAndPitchExperimentalSettings::GetReduceImagingOverride()
{
    return {};
}
