# Difference equation calculator

Adapted from the local `difference_equation_calc` project at `da6f6f9289d1330f674c9219ef9e274d7b5f5c37`. This library contains the simulator, filter design, measurements, presets, code generation, selected plot widgets and their tests. The workbench owns navigation, editing, caching, job delivery and clipboard-based project exchange in `crates/clip-workbench/src/tools/difference`.

Local changes include egui 0.37 layout adjustments, bounded formula parsing, direct writes to preallocated history buffers, cancellation between sweep points and parameter-family runs, and display fixes. The standalone app, file dialogs and unused token lexer are omitted.

Run `cargo test --release -p difference_equation_calc` from the workspace root.
