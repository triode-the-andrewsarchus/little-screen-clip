Gerber RS-274X/X2 and Excellon drill parsing and layer flattening use
[`lib_gerber_edit`](https://crates.io/crates/lib_gerber_edit) (MIT License, Copyright (c) 2025 Nico Lube),
built on `gerber_parser` and `gerber-types` (MIT OR Apache-2.0).

KiCad S-expression parsing, symbol `extends` resolution, and schematic/symbol
vector extraction use [`eda-view`](https://crates.io/crates/eda-view) (MIT License,
from `kct`), which incorporates KiCad S-expression/schema code derived from
`kicad-tools` (Copyright 2024 RJ Walters, MIT OR Apache-2.0) and the KiCad
NewStroke vector font (CC0-1.0, KiCad Developers).

SPICE netlist parsing and SPICE rawfile decoding use
[`dune-netlist`](https://crates.io/crates/dune-netlist) and
[`dune-raw`](https://crates.io/crates/dune-raw) (BSD-3-Clause License).

The native PADS SDB reader uses the
[Pomelo Desktop PADS importer](https://github.com/HaiwenZhang/Pomelo-Desktop/tree/0698da9f085bc87c2219c789d072155b756a74c7/crates/pomelo-import/src/formats/pads)
([Apache-2.0](https://github.com/HaiwenZhang/Pomelo-Desktop/blob/0698da9f085bc87c2219c789d072155b756a74c7/LICENSE))
as a reference for binary record layouts. Geometry checks use the
[KiCad PADS QA boards and ASCII exports](https://github.com/KiCad/kicad-source-mirror/tree/master/qa/data/pcbnew/plugins/pads).
