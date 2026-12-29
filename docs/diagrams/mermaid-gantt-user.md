# Plan work with a Mermaid Gantt chart

Open [Prototype build](../examples/diagrams/build.mermaid) in Files and
choose **Diagram**. In an empty Mermaid file, choose **Gantt** from the
examples. **Schedule** shows the tasks in file order. **Rendered** shows
the Mermaid image, which can arrange the tasks differently.

## Move a deadline

Drag **Pin map** two days to the right. Its original outline stays visible
while **Route board** and **Fit check** move to their new dates.
**Design** keeps its fixed start. Release to apply the change or press
Escape to cancel. A single **Undo** restores the original schedule.

- Drag the right edge to change how long a task takes. For a task with a
  fixed end date, this moves that date.
- Drag the left edge to trim a task while preserving its finish. This grip
  appears when the start is fixed and the calculation can preserve the end.
- Select a task to see its dates under **Timing**. Use **Pick** to choose
  a fixed start or end on a calendar. For a duration, adjust **Length**,
  choose its unit and select **Set**. A task with a fixed end also accepts
  a duration such as `90m` in the **End** field.
- Try [Shift handoff](../examples/diagrams/shift-handoff.mermaid) to plan
  part of a day. Zoom in for finer time steps. Select **Zoom task** or
  press Z to frame a short task in a long plan. **Fit to view** restores
  the full time span.

Hover a task for the full name and dates. The name column and time scale
stay visible while you scroll. **Hide preview** makes more space for
the schedule and its controls.

## Add work and dependencies

Enter a **New task** name, duration and section. **Add task** puts it at
the end of the chosen section. Choose **+ New section** to create a group
with its first task. To choose the dates directly, drag across **Draw a
task** below the last row. This uses the selected section and the width
you draw.

Drag a circle at the end of a bar to the row that should follow it.
The new task starts after every listed predecessor has finished. Existing
predecessors stay connected. To create a new task with that link already
set, right-click a task and choose **Add successor**.

Open **Links** to inspect a task's constraints. Click another task's name
to follow a link in either direction.

- **Add predecessor** sets or extends an `after` dependency on a start.
- **End at task start** replaces a length or fixed end with an `until`
  dependency. The earliest linked start determines the finish.
- **Detach** removes one dependency. Removing the last one fixes the
  current date in the file when its date format can express it.

The editor rejects cycles. To move a task whose start follows another
task, adjust the predecessor or detach the link.

## Set the working week

Open [Spring release](../examples/diagrams/spring-release.mermaid) and
choose **Calendar** (or **Days** in a narrow window). Toggle **Exclude
weekends**, choose the weekend pair or select other days off. Excluded
days are shaded in the grid and crossed out in the date picker.
Mermaid can finish a bar at the end of the working week and start its
successor on the next working day. **Timing** shows both dates when
they differ.

**Inclusive fixed end dates** includes the whole named day when you enter
a fixed end. **Show upper axis in preview** adds a second scale to the
rendered image. Use **Source** for individual holidays and exceptions.

## Organize and find tasks

Drag a name to reorder its row or move it into another section. **Details**
also lets you move, duplicate or remove a task and rename its section.
Changing a task's **ID** updates the references to it. Keep IDs unique.
Detach dependents before deleting a task.

On narrow displays, open **Status** under **Timing** to see the task flags.
**Active** and **Done** track progress. Use **Critical**
to flag important work, **Milestone** for a diamond or **Marker** for
a vertical reference line. A zero-length milestone marks its exact
start. Mermaid places a milestone with a duration halfway through it.

Press Ctrl+F to search by task, ID, section or status, then press Enter
to jump to a match. Click the grid to use these shortcuts.

| Key | Action |
| --- | --- |
| Up, Down, Home, End | Select a neighboring, first or last task |
| Left, Right | Move a task with a fixed start |
| Shift+Left, Shift+Right | Shorten or lengthen a task |
| Z | Zoom to the selection |
| F2 | Edit the task name |
| L | Inspect dependencies |
| D | Toggle Done |
| Insert | Add a successor |
| Delete | Remove an unreferenced task |

Use **Source** for unusual date formats, compound lines, click actions
and changes that would renumber implicit IDs or redirect an implied
start. The schedule supports up to 512 tasks. Choose **Save** to write
your changes.
