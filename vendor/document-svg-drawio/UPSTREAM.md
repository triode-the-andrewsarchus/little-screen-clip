# Native draw.io renderer source

Pristine selected files from `document-svg` 2.0.2, revision
`e1284f0e5d1ce25328185524a129bc6a79f8b584`.

Upstream: https://github.com/ryusui-hiro/document-svg
Package: https://crates.io/crates/document-svg/2.0.2
License: MIT OR Apache-2.0; original license texts retained.

This import contains the draw.io reader/renderer, page IR, SVG writer and
supporting XML/error/SVG-validation sources. Unrelated Office, PDF, CAD,
CLI, font-loading and language-binding implementations are omitted.
`Cargo.toml.upstream` records the original manifest; it is not a build manifest.
The import commit precedes local adaptations so those remain reviewable.

## Local adaptations

- Focused library manifest uses existing base64/flate2/quick-xml/serde families.
- Memory-only input; no external library paths, file discovery or converters.
- Retain original inline stencil handling and embedded-SVG validation.
- Public bounded SVG report retains page metadata and compatibility warnings.
- Public page IR and SVG writer remain available for future native editing.
- Parsing budgets and a cumulative SVG output budget constrain preview work.
- A data-only page codec reuses the renderer’s bounded decoder. It also
  re-encodes edited pages with URI escaping, raw DEFLATE and Base64.
- The local editor and renderer share orthogonal routing. A single
  waypoint outside the run between facing ports creates a detour that
  avoids retracing the same segment.
- Project an aligned bend onto the terminal sides for unpinned orthogonal
  links. Parallel routes keep the coordinates of their individual bends.
- The editor reads HTML cell labels through the renderer’s text runs.
- The canvas and SVG share electrical symbol geometry, rotated terminals
  and free edge endpoints. Stencil identifiers and connection conventions
  follow the draw.io v24.7.17 electrical library.
- Resolve object and ancestor properties for display while preserving the
  original label template. Keep UML lifeline heads and activation bars
  aligned with their message endpoints.
- Read the bundled CC BY 4.0 geometry and public-domain country outlines
  through the same stencil interpreter as inline artwork. See
  [third-party notices](THIRD_PARTY_NOTICES.md) for sources and modifications.
- Share elbow routing and preserve relative labels on the authored route.
  Keep the connector stroke clear around its label.
