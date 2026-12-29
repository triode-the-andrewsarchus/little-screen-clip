# Native PlantUML renderer

plantuml-core 0.5.4, MIT, Copyright (c) 2026 plantuml-rs contributors.
Ported code derives from PlantUML, copyright (C) 2009-2026 Arnaud Roques,
under its MIT license option. The original license follows in this combined
notice. This does not import a GPL-only Java binary or require a JVM.

Source: https://github.com/bjornharrtell/plantuml-rs
Original crate revision: e4806bd9daa7d9542d219d05788cef60a0846f24
The released crate and the repository's original MIT notice were imported
separately before local modifications. See `vendor/plantuml-core`.

Local changes include the manifest's shared Graphviz 1.2.0 pin, an
additive render-report API retaining warnings, an additive checked block
splitter that reports incomplete diagrams, and use-case symbols for typed
leaves without explicit artwork. Local rendering changes also address
map fields, labels, legends, timing tracks, notes, action markers and local
resource aliases. Original string-returning and
permissive splitter APIs remain available. The application adapter uses only
bundled resources, bounded embedded images and the existing worker/SVG pipeline.

The bundled C4-PlantUML sources are MIT, copyright Ricardo Niepel, kirchsth and
contributors; their original notice follows. The upstream crate has already
rewritten inter-library includes to bundled C4 resources, as described in its
`stdlib/README.md`. Its original theme files retain individual author/license
headers, including MIT and Apache-2.0 themes. The Apache-2.0 text is included
elsewhere in this combined license output. PlantUML's numerical font metrics
remain part of the upstream port; the application's bundled outline fonts retain
their existing SIL OFL notices.

No third-party editor UI is included. Omaspec (MIT, iced) and the native port's
VS Code preview were evaluated as editor references; the shared egui source/live
preview editor keeps its existing guarded save/history lifecycle.


The additional MIT license texts included here cover the following packages.

- Archimate-PlantUML, copyright (c) 2019 Ebby Peter. Version
  [12f7a14](https://github.com/plantuml-stdlib/Archimate-PlantUML/tree/12f7a140bdd4d9f82ec730b8ac51f2294e45f53e)
  supplies macros, style definitions and icons reduced to 20-pixel masks.
- plantuml-office, copyright (c) 2018 Roman. Version
  [295c1f7](https://github.com/Roemer/plantuml-office/tree/295c1f7bd9159e5da6f01962e0d6554a018bda30)
  supplies selected Office 2014 sprite definitions.
