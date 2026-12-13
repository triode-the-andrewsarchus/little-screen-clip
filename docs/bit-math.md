# Bit math

Press **F4** and select **Bit math**. Click a bit to toggle it, or type an expression at the bottom and press Enter. The highest bit is on the left. Each group of four bits has its hexadecimal digit underneath.

![Bit math in the workbench](assets/bit-math.png)

## Inspect a field

Drag across the bit buttons to select a range. The two endpoints are inclusive. With an empty prompt, press **Space** to invert the selected bits. **Copy mask** copies a hexadecimal word with ones at the selected positions. Type a replacement and press **Set** to change only those bits. **Pin** compares the current word against a snapshot. Orange dots indicate changed bits and the Hamming distance counts them. Different widths compare with zero extension. Use **Unpin** to clear the comparison.

![Bit selection with a pinned reference](assets/bit-selection.png)

Use **Details** for signed or unsigned fixed-point values with a custom fractional width. Enter a value and press **Encode** to round it into the active word. Float details include the adjacent representable numbers, the spacing (ULP) and rounding error for decimal input. The color chip treats 24 bits as RGB and 32 bits as RGBA, with red in the highest byte. Hover for channels or click to copy.

## Byte order

With **32 bit** selected, enter `0x12345678`. The big-endian row shows `12 34 56 78` and the little-endian row shows `78 56 34 12`. **Swap endianness** changes the word to `0x78563412`. Leading zero bytes participate in the swap. **Reverse bits** reverses the entire sequence of bits.

Use the **Hex BE / LE** switch beside the input to choose how standalone hex values are read. Include the `0x` prefix. A single literal such as `0x1234` keeps the selected word width and reverses only the written bytes in LE. Masks inside expressions always keep their numeric value.

Click a byte row to edit it, or enter 1, 2, 3, 4 or 8 space-separated bytes with a leading `0x`. Separated bytes set the word size. For example, `0xFF 00` in LE produces the 16-bit word `0x00FF`.

## Parity and checksums

Parity describes the number of set bits. The even and odd bits are the bits to append to achieve each parity.

For words of two bytes or more, **BE** and **LE** select the byte order used for the checksums without changing the word. The calculation uses the actual bytes, including leading zeros. Hover over each result for its constants. The algorithms are CRC-16/IBM-3740 (CCITT-FALSE), CRC-32/ISO-HDLC, CRC-32C (Castagnoli) and 32-bit FNV-1a.

**CRC-8 (Custom)** and **CRC-16 (Custom)** use the same checksum byte order and also work on single bytes. Enter the polynomial without its highest term and the initial register value in hexadecimal, optionally prefixed with `0x`. The defaults are `07` / `00` and `1021` / `FFFF`. By default both process the most significant bit first. **Details** exposes input byte reflection, register reflection and final XOR. Valid settings are saved automatically in `bit-crc.json` in the user configuration directory.

## Unix time

32- and 64-bit words show signed seconds since the Unix epoch in UTC. A 32-bit word with its high bit set also shows unsigned seconds. A 64-bit word also shows milliseconds. For dates beyond the calendar’s limits, the readout shows **Before** the earliest displayable date or **After** the latest one.

## Expressions

In the input field, press **Up** and **Down** to browse the last 128 successful submissions and their hex byte order. Down past the latest submission restores your draft. Press Enter to evaluate the recalled expression against the current word and width.

The flags always show whether the word is zero or has its sign bit set. Carry (borrow on subtraction) and signed overflow show a dash until an integer arithmetic operation provides them.

The initial width is 32 bits. A whole number such as `-1` uses integer arithmetic. A decimal or scientific literal such as `1.123` or `1e-3` uses Float64 at 64 bits and Float32 otherwise. Floating-point arithmetic accepts parentheses and the four basic operations, such as `1.123 + 0.123`. In `(x - 0.25) / 2`, x reads the current bits as a float. Each operation rounds at the selected precision. Use `f32:1`, `f64:1`, `Q15:0.5` or `Q31:0.5` to specify a format.

Changing the width preserves the low bits. Widening fills new bits with zeros unless **Sign extend** is checked. Undo and Redo restore the word and its width.

| Input | Effect |
|---|---|
| `x & 0xFF` | Keep the low byte |
| `x \| (1 << 12)` | Set bit 12 |
| `x ^ 0b1010` | Toggle bits 1 and 3 |
| `(x >> 4) & 0o17` | Extract bits 4 through 7 |
| `~x` | Invert every bit |

Integer arithmetic wraps to the active width. Use `%` for unsigned remainder. For the outer arithmetic operation, C reports unsigned carry (borrow on subtraction), V reports signed overflow, Z reports zero and N reports a set sign bit. Division and right shift are unsigned. **SAR** copies the sign bit when shifting right. **ROL** and **ROR** rotate within the selected width.

## Other interpretations

Click a numeric value to edit it or its copy icon to copy the displayed representation. Float32 and Float64 reinterpret the bits as IEEE 754. The 32- and 64-bit grids always color the sign, exponent and fraction to match the readout. Q15 and Q31 interpret the low 16 and 32 bits as signed fractions. Shorter words are zero extended. Entering a float or fixed-point number selects its corresponding width. In Q formats, positive unity saturates at the largest representable fraction.
