# Offline Vega example tables

The data in `data/` comes from the [Vega example collection](https://github.com/vega/vega-datasets/tree/d6242eb1a61366ad9a1ff8ad6b7a50680bf3d171/data).
Each decompressed file matches [vega-datasets 3.3.1](https://registry.npmjs.org/vega-datasets/-/vega-datasets-3.3.1.tgz)
byte for byte. The worker reads its own compressed bytes. It never connects
to the catalog. The [upstream package metadata](https://github.com/vega/vega-datasets/blob/d6242eb1a61366ad9a1ff8ad6b7a50680bf3d171/datapackage.json)
identifies sources and rights for individual datasets.

## Sources and notices

- `us-10m.json` and `world-110m.json` come from Michael Bostock's
  [US Atlas](https://github.com/topojson/us-atlas/tree/d6968f52f5418bc71afc64e034cbfdba8d898de4)
  and [World Atlas](https://github.com/topojson/world-atlas/tree/a912c0a22c3fbd1979cb6defdd6389d8c35e7c2a).
  See both ISC notices in `licenses/`. The underlying sources are the
  [US Census Bureau](https://www.census.gov/geographies/mapping-files/time-series/geo/cartographic-boundary.html)
  and [Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/).
- `airports.csv` is the historical [Vega airport table](https://vega.github.io/vega-datasets/datasets/airports/).
  The catalog credits the FAA and lists US government works terms. It does
  not identify the exact vintage of the extraction.
- `flights-airport.csv` and `flights-200k.json` are derived by Vega from
  [Reporting Carrier On-Time Performance](https://www.transtats.bts.gov/TableInfo.asp?gnoyr_VQ=FGJ&QO_fu146_anzr=b0-gvzr),
  US Department of Transportation, Bureau of Transportation Statistics.
  The latter includes all 200,000 observations.
- `unemployment.tsv` uses county rates from the US Bureau of Labor Statistics
  [Local Area Unemployment Statistics](https://www.bls.gov/lau/).
- `annual-precip.json` is Vega's 2016 precipitation grid derived from
  [NOAA / NCEP Climate Forecast System version 2](https://www.cpc.ncep.noaa.gov/products/people/wwang/cfsv2_fcst_history/).
- `cars.json` is the Vega JSON adaptation of R. Quinlan, [Auto MPG](https://doi.org/10.24432/C5859H)
  (1993), [UCI Machine Learning Repository](https://archive.ics.uci.edu/dataset/9/auto-mpg),
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Compared with
  the 406-row original, Vega changes field and origin labels, expands dates
  and modifies five names and thirty year labels.
- `volcano.json` contains elevations of Maungawhau digitized by Ross Ihaka.
  The [R data source](https://github.com/wch/r-source/blob/61991c3eec8b9e3511ac0352c1bfdc3bfad3a7d9/src/library/datasets/data/volcano.R)
  and GPL v2 notice are supplied in `licenses/r-volcano.R` and
  `licenses/r-COPYING`. The data is also published with the
  [D3 contour example](https://observablehq.com/@d3/volcano-contours).
  See `licenses/d3-LICENSE`. The JSON presents the 87 by 61 grid with its
  north-south order reversed. Use this grid only for illustration.

## Reproduction

Verify `SHA256SUMS` against the files extracted from `package/data`, then
compress each listed file with `zstd -14`. The separate `optional.sha256`
lists hashes of additional upstream CSV, TSV and JSON files up to 2 MiB
that also matched the pinned repository's Git blobs. Only the hashes are
distributed for these optional samples. The worker accepts an installed file
only under its exact catalog name and with a matching digest. Each optional
sample retains the terms of its original publisher.
