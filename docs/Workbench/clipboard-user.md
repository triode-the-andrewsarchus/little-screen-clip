# Clipboard and Little Screen

The two large cards are the **Left Hand** and **Right Hand**. The small cards hold earlier copies. The USB screen shows the cards even when the workbench is closed. Use the mirror in **F1** to work with them. The physical display needs no touch input.

## Quick Palette

Copy a line of text on the desktop. It appears in the Left Hand and the previous item moves to **L PRIOR(1)**, or **L1**. Copy another line and watch the first one move to **L2**. Use the Right Hand to keep something handy while the Left Hand changes. The example shows three left history cards and one right history card. With two left history cards configured, **R2** takes the place of **L3**.

![Quick Palette with sample cards in both hands and their history](screen:tool-quick-palette)

Click cards in the order you want a tool to read them. Click a selected card again to remove it while keeping at least one selected. Right-click for a closer look. Drag **Harbor** from **L PRIOR(3)** onto the **Right Hand** to exchange their contents. **Undo**, at the far left, holds a separate recovery copy.

With the cursor outside a text field, these keys set up common operations on the desktop.

| Key | Cards or action |
| --- | --- |
| **0** | Left Hand alone |
| **Space** | Both hands |
| **1** or **2** | Left Hand with L1 or L2 respectively |
| **3** | Left Hand, L1 and L2 in order |
| **S** or **X** | Swap the selected pair |
| **Enter** | Run the selected action and paste |
| **Esc** | Dismiss the workbench |

## Recent audio

At the bottom of Quick Palette, drag across the waveform. The selected times count back from the end of the snapshot. The duration in parentheses is the length of the cut. On the desktop use **Space** to play the selected region, **Ctrl+C** to copy it and **Esc** to clear it. Right-click the waveform for the [full audio editor](../Studios/media-user.md#audio). **Refresh** or **Ctrl+R** requests a new snapshot. This example uses a generated four-second sweep every time.

## Using the physical display

Start the daemon with `./launch.sh start`, then open `./launch.sh ui`. Check `clipctl status` if the mirror changes but the screen stays blank. Virtual mode lets you use the same slots without attached hardware. After reconnecting, `clipctl refresh` requests a fresh frame.

Bind `clipctl copy --hand right` and `clipctl paste --hand right` to desktop shortcuts. The copy command captures the active selection for the Right Hand and normally restores the Left Hand clipboard. This lets you alternate between two snippets without searching through history. Use `clipctl undo` for a recorded undoable change. Ordinary copies have their own history in the small cards.

Use `clipctl lock` to blank the display and `clipctl unlock` to show the cards again. Check the screen before sharing your workspace. The examples here only change their own sample cards.

## Finding a tool

Press **Ctrl+K** on the desktop. Type part of a name such as `bit` to narrow the list, then choose the matching tool. The category keys across the top provide another route.

![Tool finder open over the workbench](screen:tool-finder)

## Automatic actions

Press **F2**. Enable **Clean Tracking from Links** to apply that rule as new clipboard content arrives. To check the result on the desktop, copy an address containing a tracking parameter and inspect the Left Hand before pasting. Turn the rule off when you need the original address intact.

![Automatic clipboard actions](screen:tool-auto-actions)

## Node Flows

Press **F3**. Follow a connection from **Left Hand Source** to a transformation and then to **Set in Left Hand**. **Prompt or Hand Text** can ask for input instead. Try opening **Pad and Caption** to see a connected example. **Add Node** inserts another step. Drag the background with the middle or right button to pan and use the wheel to zoom.

![Flow editor with node controls and canvas](screen:tool-node-flows)

Use **New** to start a separate flow. **Clear** empties the canvas. Check the destination before choosing **Run** on the desktop. **Save As** gives a variation a separate name. Desktop clipboard changes, running scripts and saved flows are outside the web example.

## Compare text

Select two text cards in the order you want to compare them. Read the sides as the earlier and later versions. Look for a change inside a line before copying the revised text. Swapping the inputs reverses the direction of the comparison.

![Text comparison](screen:tool-diff)

## Compare bytes

Use the binary comparison when line breaks or text encodings hide the difference. Locate the first changed byte by its offset, then compare the surrounding values on both sides. An insertion can move every subsequent byte.

![Binary comparison](screen:tool-binary-diff)

## Component gallery

Use the component gallery to compare the workbench controls in one place. Try a button, a choice and a text field. The hover, selected and disabled states are the same visual cues used throughout the tools.

![Workbench component gallery](screen:tool-components)
