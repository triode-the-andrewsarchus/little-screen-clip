# Bit math

Press **F4** and select **Bit math**. Click a bit to toggle it, or type an expression at the bottom and press Enter. The highest bit is on the left. Each group of four bits has its hexadecimal digit underneath.

![Bit math in the workbench](assets/bit-math.png)

## Byte order

With **32 bit** selected, enter `0x12345678`. The big-endian row shows `12 34 56 78` and the little-endian row shows `78 56 34 12`. **Swap endianness** changes the word to `0x78563412`. Leading zero bytes participate in the swap. **Reverse bits** reverses the entire sequence of bits.

Click either byte row to edit it or choose **Bytes BE** or **Bytes LE** beside the input. Paste 1, 2, 4 or 8 hex bytes. The number of bytes determines the word size. For example, `FF 00` in Bytes LE produces the 16-bit word `0x00FF`.

## Expressions

Integer mode defaults to 32 bits. Changing the width preserves the low bits and fills any new high bits with zeros. Undo and Redo restore the word and its width.

| Input | Effect |
|---|---|
| `x & 0xFF` | Keep the low byte |
| `x \| (1 << 12)` | Set bit 12 |
| `x ^ 0b1010` | Toggle bits 1 and 3 |
| `(x >> 4) & 0o17` | Extract bits 4 through 7 |
| `~x` | Invert every bit |

Integer arithmetic wraps to the active width. Division and right shift are unsigned. **SAR** copies the sign bit when shifting right. **ROL** and **ROR** rotate within the selected width.

## Other interpretations

Click a numeric value to edit it or its copy icon to copy the displayed representation. Float32 and Float64 reinterpret the bits as IEEE 754. The 32- and 64-bit grids always color the sign, exponent and fraction to match the readout. Q15 and Q31 interpret the low 16 and 32 bits as signed fractions. Shorter words are zero extended. Entering a float or fixed-point number selects its corresponding width. In Q formats, positive unity saturates at the largest representable fraction.
