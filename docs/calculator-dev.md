# Standard calculator

## Engines

A workspace build produces the workbench and the Woxi 0.5.0 worker. For a targeted build run

```sh
cargo build --release -p clip-workbench -p clip-calc-engines
```

Sage is optional. The selected Python must support `python3 -I -c 'import sage.all'`. To enable Giac, install its native library and headers, then build the optional Rust helper with [giacrs](https://crates.io/crates/giacrs).

```sh
cargo build --release -p clip-calc-engines --features giacrs --bin clip-giac
```

Keep the helpers beside the workbench executable. Each engine runs in a separate process with a bounded queue, a 12-second limit per calculation and a 4 GiB virtual memory limit. Clearing the tape discards outstanding requests. The Casette compiler supplies friendly syntax. The adapter accepts a subset of the lowered math language and sends structured nodes to allow-listed operations. Arbitrary Python, general programs, 3D plots and optimization commands are outside this first version.

## Local timing

On the Ryzen 9 5900XT, three persistent workers ran 159 common inputs from the [earlier suite](sage-evaluation-dev.md) concurrently. The subset covers all 140 primitive and definite integral cases and 19 arithmetic, limit and algebra cases. Each case waited for all three results. The probe timed parsing, evaluation and plain output, including inconclusive answers. It excluded GUI rendering and sample checks. Warm figures use the median timing for each case across four repeats.

| Engine | Startup in this run | Warm median | Warm p95 |
|---|---:|---:|---:|
| Woxi main 4a126b37 | 3 ms | 0.53 ms | 3.52 ms |
| Sage 10.10 | 547 ms | 0.53 ms | 10.94 ms |
| Giac 2.1.0.1 via giacrs 0.1.3 | 10 ms | 0.31 ms | 2.28 ms |

Including transport, the median wait for all three was about 1.1 ms and p95 about 38 ms. Startup varied with machine load. The Giac timing run did not score correctness across the suite.
