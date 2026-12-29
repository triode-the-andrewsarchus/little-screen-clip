# vega 6.4.0

Upstream npm distribution imported 2026-11-13. The checksums below
identify the original files.

- Repository: https://github.com/vega/vega
- Upstream commit: `adf0ae7cd5dbc5bd0d7b4fb5566a68adf14cac3f`
- Archive: https://registry.npmjs.org/vega/-/vega-6.4.0.tgz
- npm integrity: `sha512-rHXCq2LpEWCLMjXBEj7hocY9G0/i5TGYRayGGSj06VTF4+l2IG2Z7oeZKCjWbUh/7hTE/mVhbaOPB72wCElh6g==`
- Package license: BSD-3-Clause; see `LICENSE`.

- `LICENSE`: SHA-256 `63727832aaf62004a2b249c933e327f3c90caf49e41a72f4bf436edf632cbda8`
- `package.json`: SHA-256 `e0feb8e0b7eb9f48c5b896f80ea2231d519ab8822532cab2a935c60cbd78b96c`
- `build/vega.js`: SHA-256 `f641e7d56f0571b6300d933a8c471818e990bb2ebbf0b09d2ad991289cdafde0`
- `build/vega.min.js`: SHA-256 `8f6a3587cf8d4f42c7e08120e3eb05d067e746d554e39d2dcf52acc0bd5ba28f`

## Local change

The preview uses the readable `build/vega.js`. The seven added lines at
the start of `sort$1(values, index)` let the worker supply a stable ordering
for a large array of finite numbers. Remove those lines, including the two
comment lines, to recover the upstream digest. The original comparator runs
when the callback is absent or declines the input. The minified file remains
unchanged.

The modified `build/vega.js` has SHA-256
`01fa49f1dabc07e0a57ff5414ecf463e456b84398e5189e0a130594d21eccc90`.
