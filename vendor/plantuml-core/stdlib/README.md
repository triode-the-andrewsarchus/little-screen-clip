# Bundled standard library

Vendored sources for `!include <lib/name>`. `tim::stdlib` maps a reference to the files here.

## c4

[C4-PlantUML](https://github.com/plantuml-stdlib/C4-PlantUML), MIT (see `c4/LICENSE`), 3,361 lines across seven
`.puml` files. Vendor the files verbatim except for one change: the upstream guard

```
!if %variable_exists("RELATIVE_INCLUDE")
  !include ./C4_Context.puml
!else
  !include https://raw.githubusercontent.com/plantuml-stdlib/C4-PlantUML/master/C4_Context.puml
!endif
```

is rewritten to `!include <c4/C4_Context.puml>`, so the bundle includes itself instead of fetching from the network.

The offline resolver also recognizes the exact
`https://raw.githubusercontent.com/plantuml-stdlib/C4-PlantUML/master/`
names of these seven files. Those names are aliases for the local copy.
There is no request or redirect. Other hosts, revisions, paths and query
strings do not resolve.

## archimate

[Archimate-PlantUML](https://github.com/plantuml-stdlib/Archimate-PlantUML/tree/12f7a140bdd4d9f82ec730b8ac51f2294e45f53e),
MIT, Copyright (c) 2019 Ebby Peter. See `archimate/LICENSE`.

The two macro files and shared style come from
`dist/plantuml-stdlib/stdlib/archimate`. The 61 drawings in its
`ArchimateSprites.puml` supply the local glyphs in `archimate/sprites.txt`.
Each name omits the upstream `-svg` suffix. Each following row holds a
20 × 20 four-bit coverage mask in scan order, obtained by rendering the
SVG with librsvg at that size and rounding each alpha value divided by 17.
The usual sprite painter supplies the foreground color. The
`jar:archimate/` spelling resolves only these names in memory.

## office

[plantuml-office](https://github.com/Roemer/plantuml-office/tree/295c1f7bd9159e5da6f01962e0d6554a018bda30),
MIT, Copyright (c) 2018 Roman. See `office/LICENSE`.

The selected infrastructure, device, security, cloud, application and user
definitions come from `office2014/` without changes. The list in
`src/tim/stdlib.rs` is exhaustive. Unsupported names fail locally.
