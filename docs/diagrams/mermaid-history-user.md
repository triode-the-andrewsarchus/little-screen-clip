# Draw a Git history in Mermaid

Open [Release branches](../examples/diagrams/changes.mermaid) in **Diagram** or
choose **Git history** in a blank Mermaid file. Changes affect only the diagram
text. No Git commands run against a repository.

## Try a release

1. Drag the **editor** branch name onto the **main** lane to merge its latest
   commit. The inspector also offers **Merge into** when a branch is selected.
2. Choose **Undo**. Now drag just the **Focus** commit onto **editor** to
   cherry-pick that change. A dashed connection shows where it came from.
3. Select **Base**, choose **+ Branch**, enter a name and create the branch.
   The branch starts at that earlier commit. Later work stays on its original
   branches.
4. Click **+** at the right end of your new lane. Type a commit ID, add a tag
   or choose **Highlight**, then press **Apply**. Check **Rendered** and save
   the file.

## Work with branches and commits

- **HEAD** marks the checked-out branch. Click a branch name to inspect it,
  check it out, rename it or jump to a commit. Renaming updates its checkouts
  and merges too. The default branch name belongs to the diagram configuration.
- Shift-drag a branch name onto another branch to change the lane order.
  The **Up** and **Down** buttons do the same. The default branch stays in
  place. Use **Source** if the file configures a custom main branch order.
- **+ Commit** adds a commit at the tip of the selected branch. Select an
  earlier commit and use **+ Branch** when you want a different starting point.
- Select a commit to edit its ID, message, visual mark and tags. Use **+ Tag**
  to add another tag. Clear a tag and apply to remove it. **Line** jumps to
  the statement in **Source**.
- Under **Parents**, click a commit to follow the history. When cherry-picking
  a merge, choose **Pick base** to set the parent used for the pick. An
  unnamed source or parent receives an ID in the same edit. To pick the
  same change again, follow **Picked from** back to the original.
- **Delete** is available for commits without dependent branches or commits.
  A newly created empty branch can also be removed. **Undo** reverses an
  entire operation, including any generated checkouts or ID changes.

## Navigate the history

After clicking the canvas, use Left and Right to step through commits, Up and
Down for branches, and Home or End for the first or last commit. Scroll to
zoom, drag empty space to pan and choose **Fit** to see the whole graph.
Branch names stay visible as you pan across longer histories.
Press Escape to cancel a drag.

The editor keeps time running left to right. **Output** sets the rendered
diagram direction to left-to-right (**LR**), top-to-bottom (**TB**) or
bottom-to-top (**BT**). Click the title to edit it.

Use **Source** for configuration, multiline commands, escaped identifiers,
duplicate commit IDs or histories with more than 384 commits or 48 branches. The
[Mermaid editing guide](mermaid-editor-user.md) covers other diagram types.
