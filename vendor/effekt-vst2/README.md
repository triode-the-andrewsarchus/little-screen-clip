# effekt-vst2

Little Screen Clip uses the [0.1.0 crate](https://crates.io/crates/effekt-vst2/0.1.0)
with a local patch for VST2 input. The source archive SHA-256 is
`8bb7af585905010294c138a90af6aa16821913e44aa277f46243ac5f3626ba08`.
The published manifest is used. The three changes in `src/abi.rs`, `src/lib.rs`
and `src/host.rs` raise and expose the fixed host-to-device capacity from
64 to 512 events per block and retain the original callback bound. A full
15-member MPE setup alone uses 96 messages at the same sample. The worker
checks the public limit before handing over a block to avoid dropping events.

VST 2.4 host implementation for [**Effekt**](https://crates.io/crates/effekt/0.1.0), a library for
hosting audio plugins. VST 2.4 support is specific to Effekt; upstream
truce-rack does not host VST2.

It uses an original VST 2.4 ABI declaration and `libloading`, with no Steinberg
SDK and no C++ glue. It implements scan,
load, audio processing, MIDI and SysEx I/O, parameters, programs, opaque chunk
and parameter state, host transport (`audioMasterGetTime`), plugin latency
(`AEffect::initial_delay`), and VST2 editors. Shell plugins are enumerated
through `effShellGetNextPlugin`.

VST2 only defines 32-bit float audio, so the wrapper implements
`Plugin<f32>`. Both `processReplacing` and the legacy accumulating `process`
callback are supported.

## Usage

```toml
[dependencies]
effekt-core = "0.1.0"
effekt-vst2 = "0.1.0"
```

```rust
use effekt_core::scanner::PluginScanner;
use effekt_vst2::Vst2Scanner;

let plugins = Vst2Scanner::new().scan()?;
for info in &plugins {
    println!("{info}");
}
```

## License

MIT or Apache-2.0, at your option. The VST 2.4 ABI declarations are original
to this fork and use the same dual license. The implementation is
fundamentally different from the reference sources that informed it, and
attribution to those original authors is preserved in the repository `NOTICE`
file.
