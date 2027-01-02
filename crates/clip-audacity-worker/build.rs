// SPDX-License-Identifier: GPL-3.0-only

fn main() {
    let pitch = "native/pitch";
    let audacity = "native/pitch/upstream/audacity";
    let pffft = "native/pitch/upstream/pffft";
    println!("cargo:rerun-if-changed={pitch}");

    let mut cpp = cc::Build::new();
    cpp.cpp(true)
        .std("c++17")
        .opt_level(2)
        .flag_if_supported("-ffp-contract=off")
        // Upstream sources are kept byte-for-byte, including their diagnostics.
        .warnings(false)
        .define("TIME_AND_PITCH_API", "")
        .include(audacity)
        .include(pffft)
        .files([
            format!("{pitch}/pitch.cpp"),
            format!("{pitch}/settings.cpp"),
        ]);
    for source in [
        "AudioContainer.cpp",
        "DummyFormantShifterLogger.cpp",
        "FormantShifter.cpp",
        "FormantShifterLogger.cpp",
        "StaffPad/FourierTransform_pffft.cpp",
        "StaffPad/TimeAndPitch.cpp",
        "StaffPadTimeAndPitch.cpp",
        "TimeAndPitchInterface.cpp",
    ] {
        cpp.file(format!("{audacity}/au3-time-and-pitch/{source}"));
    }
    cpp.compile("audacity_pitch");

    cc::Build::new()
        .opt_level(2)
        .flag_if_supported("-ffp-contract=off")
        .warnings(false)
        .file(format!("{pffft}/pffft.c"))
        .compile("audacity_pffft");
}
