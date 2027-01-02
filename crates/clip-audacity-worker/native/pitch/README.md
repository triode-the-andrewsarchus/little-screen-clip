# Audacity clip pitch and speed engine

The C ABI in `pitch.h` runs the StaffPad time and pitch engine used by Audacity's
clip playback path. `settings.cpp` provides Audacity's stock settings without
the preference and logging configuration dependencies. The worker's bridge
and Cargo build script use GPL-3.0-only.

The files in `upstream/audacity` are unchanged from the Audacity 4.0.2 tag,
commit `7472497768314bcd4c641ef6dc91e366d92b2fcc`. Both library directories
come from `au3/libraries`. Audacity distributes the release under GPLv3 and
specifies GPL-2.0-or-later for individual files unless otherwise noted. The
upstream license text and original source notices are included.
[Audacity 4.0.2 source](https://github.com/audacity/audacity/tree/Audacity-4.0.2)

The C sources and headers in `upstream/pffft` are unchanged from
`lib-src/pffft` in Audacity 3.7.9, commit
`86d74c770974b25188ca2f23bcce47c1181bd08a`. They are byte-identical to
Audacity 4.0.2's pinned PFFFT `09796885cd5b` with the Audacity fork patch
from the Muse dependency recipe at commit
`bf433c8f4f6f9d9897aa78d9fddcb2bbd02e42dc`. PFFFT is distributed under
the FFTPACK license included in `pffft.c` and `pffft.h`.
[Audacity 3.7.9 PFFFT](https://github.com/audacity/audacity/tree/Audacity-3.7.9/lib-src/pffft)
[Audacity 4.0.2 dependency recipe](https://github.com/musescore/muse_deps/blob/bf433c8f4f6f9d9897aa78d9fddcb2bbd02e42dc/recipes/pffft/spec.cmake)
