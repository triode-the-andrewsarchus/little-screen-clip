# Distributing the workbench tools

## Current decision

Keep the existing workspace default of MIT OR Apache-2.0 for now. A GPLv3 release is worth considering if the project wants reciprocal licensing for future modifications. The [Apache Software Foundation compatibility guidance](https://apache.org/licenses/GPL-compatibility.html) supports including Apache-2.0 code in a GPLv3 project. A workspace license edit alone would leave separate source, attribution and third-party licensing obligations unresolved.

This is a packaging review, not legal clearance. Before a license change, inventory the actual release bundle, confirm authorship and grants for adapted local projects, and retain applicable notices and corresponding source. In particular, the local `vendor/difference_equation_calc` package specifies no license in its Cargo manifest. Its README records its origin.

## Prosodic

The installed Prosodic 3.10.0 distribution identifies Apache-2.0 in METADATA and includes GPLv3 text in licenses/LICENSE.md. Check the [upstream project](https://github.com/quadrismegistus/prosodic) and resolve that discrepancy with the maintainer before bundling the package.

The workbench starts an independently runnable [scansion script](../scripts/clip_prosodic.py) as a separate process. That GPLv3 script imports the user-installed Python dependency, receives plain verse on stdin and emits JSON. Its [license text](../vendor/ditaa/licenses/GPL-3.0.txt) is already in the tree. No Python package is included in the workbench binary. This design keeps the interface small and inspectable. A subprocess alone does not settle the legal question. The [GNU GPL FAQ on aggregation](https://www.gnu.org/licenses/gpl-faq.html#MereAggregation) considers both the communication mechanism and the meaning of the exchanged data.

## Packaging checklist

- The existing calculator engine package and Woxi components declare AGPL-3.0-or-later. The media worker declares GPL-2.0-or-later and the NKI helper LGPL-3.0-only. Review each separately, including native libraries and any distribution of the helper binaries.
- The [audio asset manifest and credits](../crates/clip-workbench/assets/live_audio/README.md) cover three CC BY presets and two CC0 cabinet responses. Ship attribution, change notes and applicable notices with releases containing those assets.
- Keep Herbie, Prosodic, language models, [IC-Light and its base model](art-user.md#optional-setup) and their runtime environments outside the packaged executable. Verify each language pack separately before redistribution. A local model install does not grant a right to relicense the model.
- Inspect generated tables and datasets independently of Cargo metadata. Keep their source and attribution records. Check vendor directories, bundled fonts, media, native libraries, and helper scripts as well as the Rust dependency graph.
- Repeat the dependency check for each release platform. The initial review used `cargo metadata --offline --format-version 1 --filter-platform x86_64-unknown-linux-gnu`. Where Cargo reported a separate license file, the local ical, lib_gerber_edit and rustchord packages carried Apache-2.0, MIT and MIT/X11 texts respectively.
