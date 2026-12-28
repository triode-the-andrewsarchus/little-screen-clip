# Mermaid schedule editor

The [schedule index](../../crates/clip-studios/src/text_editor/builder/schedule.rs)
is an implementation of the shared drawing surface for `gantt`. The
inspector, grid and gesture previews operate on one immutable source
revision. The [usage guide](mermaid-gantt-user.md) covers the controls.

## Resolve the timeline

The [Mermaid source reader](../../crates/clip-diagrams/src/diagram/mermaid/source.rs)
gets typed tasks from the same parser as the disposable SVG worker.
The [Gantt adapter](../../crates/clip-diagrams/src/diagram/mermaid/gantt.rs)
supplies the omitted ISO date format. When the parser can resolve one
prerequisite before the others, the adapter prioritizes the last one to
become available for that parse. Only the resulting dates and completion
state transfer to the original model. Keep vertical markers in source order,
even though the renderer assigns them a different drawing order.

The adapter and editor both use `gantt_lines` to skip front matter, comments,
multiline configuration and accessibility descriptions. The index binds each
task to one complete source line with separate spans for the label, flags
and timing fields. Explicit and generated IDs resolve
to task indices. Each task stores both the forward and reverse relationship
lists. A reversed interval, unresolved dependency, duplicate ID or more
than 512 tasks stops graphical editing.

The [calendar](../../crates/clip-studios/src/text_editor/builder/schedule/calendar.rs)
keeps start, end and visible end separately. Excluded days can move the
next start past the last visible day. Durations use integer milliseconds
on the grid. Calendar months and years stay authored units in the inspector.
Time-only input retains its parser anchor. The date writer refuses offsets
that would wrap past midnight or lose precision. For numeric `X`, the pinned
parser reads an unsigned start in milliseconds and a strict end in seconds.

## Keep edits local

[Edits](../../crates/clip-studios/src/text_editor/builder/schedule/edits.rs)
patch the affected tokens. Renaming an ID updates matching references.
Deleting or moving a task must preserve implicit IDs, adjacent implicit
starts and click targets. Adding a dependency checks reachability before
changing the relevant field. Removing the last dependency freezes its
resolved date in the file's date format.
[Calendar controls](../../crates/clip-studios/src/text_editor/builder/schedule/work.rs)
own individual exclusions or standalone directive lines. Duplicate or
compound rules can require **Source**.

The [grid](../../crates/clip-studios/src/text_editor/builder/schedule/timeline/grid.rs)
maps elapsed time through the shared plot axis. Bars scroll with content.
The name rail and tick header stay in viewport coordinates. Hit testing
uses the same rectangles as painting. For dense plans, dependency drawing
limits background paths and keeps the selected task's neighbors visible.

A held [gesture](../../crates/clip-studios/src/text_editor/builder/schedule/timeline.rs)
owns one [forecast](../../crates/clip-studios/src/text_editor/builder/schedule/timeline/forecast.rs).
Changing a snapped position updates the proposed source. One bounded
background job reads dates at a time. It skips intermediate requests
and only publishes a result matching the current proposal. Cancellation
drops the forecast. Release passes the proposed source to the shared
validation worker for a fresh index and native render. An accepted
gesture creates one undo step. Selection follows the stable task ID.

## Regression checks

Run the focused tests and [private Files exercises](../../scripts/diagram_gantt_acceptance.py)
from the repository root. Each exercise opens an owned fixture and verifies
the bytes after Save and Undo. Use fresh output directories.

```sh
cargo test --locked -p clip-diagrams --lib -- mermaid::gantt
cargo test --locked -p clip-studios --lib -- builder::schedule
cargo build --locked -p clip-file-manager --features docs
for appearance in light dark
do
    for example in first daily shift links tasks calendar workdays release
    do
        python3 scripts/diagram_gantt_acceptance.py \
            --appearance "$appearance" --example "$example" \
            --output-dir "${XDG_CACHE_HOME:-$HOME/.cache}/gantt/$appearance/$example"
    done
done
```
