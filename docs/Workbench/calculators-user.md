# Calculators

Press **F4** in the workbench. Choose a calculator on the second row. **Electronics** and **Programmer** add a third row of related tools. Each example starts with its own values. In the desktop app, **Ctrl+K** also finds the individual pages by name.

## Standard

Enter `2 m to cm` and choose **Calculate**. Try `ans + 1 m` or use `#1 + 10 cm` to refer to the first row. **Syntax** lists examples. **Tools** controls custom units, date formats, precision and saved history. The [Standard calculator guide](../calculator-user.md) also covers functions, equations and interactive plots.

![Standard in the Calculators section](screen:tool-standard)

## Difference equations

Start with a preset and change a coefficient. Compare the sequence with its graph. In **Filter designer**, move a pole or zero and watch the response curve. The [signal lab guide](../difference-equations-user.md) explains the other views.

![Difference equations in the Calculators section](screen:tool-difference-equations)

## Bit math

Choose a word width, then flip a single bit. The number fields show different interpretations of the same pattern. Try the highest bit and compare signed and unsigned values. See [byte order and fields](../bit-math-user.md).

![Bit math in the Calculators section](screen:tool-bit-math)

## Electronics

Choose a circuit family along the top. Check the unit beside each editable number before changing it. The drawing identifies where each value belongs. [Circuit design](../calculator-design-user.md) covers the models and assumptions.

![Electronics in the Calculators section](screen:tool-electronics)

## Part markings

Choose a component and match its bands or printed code. Read the decoded value with the tolerance. For a resistor, change only the multiplier band and watch the value scale.

![Part markings in the Calculators section](screen:tool-part-markings)

## Ohm’s law

Pick a sector of the formula wheel for the two quantities you know. Enter their values, then read the equation and the remaining quantities. Change the resistance with voltage fixed and compare current and power.

![Ohm’s law in the Calculators section](screen:tool-ohms-law)

## Voltage divider

Set the upper and lower resistors beside the drawing. Start with equal values, then change the load. The plot shows how the output shifts as the load draws more current.

![Voltage divider in the Calculators section](screen:tool-voltage-divider)

## LED resistor

Choose a color or provide a forward voltage. Set the supply, number of LEDs in series and target current. Compare the calculated resistance with the predicted current for a standard resistor.

![LED resistor in the Calculators section](screen:tool-led-resistor)

## RC & reactance

Change frequency while holding the component value fixed. Compare capacitive and inductive reactance. In the RC calculation, watch how changing either component moves the time constant.

![RC & reactance in the Calculators section](screen:tool-rc-reactance)

## Filters & amplifiers

Choose a topology and follow the circuit labels to its controls. Read gain against frequency. Switch between ideal and preferred component values to see how rounding changes the response.

![Filters & amplifiers in the Calculators section](screen:tool-filters-amplifiers)

## PCB & power

Select the trace, wire or heat calculation. Check the dimensions and material assumptions, then vary one input to see its effect on the estimate. Use the [model notes](../science-calculator-expansion-user.md) to interpret the limits.

![PCB & power in the Calculators section](screen:tool-pcb-power)

## 555 & converters

For the timer, set the desired frequency and duty cycle, then compare the calculated timing intervals. For a converter, read the ripple estimate alongside the chosen component values.

![555 & converters in the Calculators section](screen:tool-555-converters)

## Resistor pairs

Enter a target and restrict the available resistor series and range. Compare candidate pairs by signed error. A negative error puts the result below the target. Check the tolerance as well.

![Resistor pairs in the Calculators section](screen:tool-resistor-pairs)

## Reference

Use the reference tables to look up component values before opening a circuit calculator. Match the unit and preferred series with the parts you have.

![Reference in the Calculators section](screen:tool-reference)

## Uncertainty

Enter `10~20` and inspect the distribution. This input describes a normal distribution centered on 15, so some samples fall outside that interval. With several inputs, compare the sensitivity bars. See [uncertainty](../science-calculator-expansion-user.md#uncertainty).

![Uncertainty in the Calculators section](screen:tool-uncertainty)

## Programmer

Use **Integers** for different representations of one number, **Modular arithmetic** for remainders, and **Combinatorics** to count arrangements. For individual bits, switch to **Bit math**.

![Programmer in the Calculators section](screen:tool-programmer)

## Integers

Enter a decimal integer and compare its binary and hexadecimal forms. Try 60 and inspect its factors, then change the value to a prime.

![Integers in the Calculators section](screen:tool-integers)

## Modular arithmetic

Set a modulus and compare a number with the remainder displayed for it. Add the modulus to the input and check which result stays the same.

![Modular arithmetic in the Calculators section](screen:tool-modular-arithmetic)

## Combinatorics

Set the size of a collection and the number of items chosen. Compare permutations with combinations. For three distinct items taken two at a time, ordering gives six arrangements and ignoring order gives three pairs.

![Combinatorics in the Calculators section](screen:tool-combinatorics)

## Herbie

Enter a floating-point expression and identify its variables. In the desktop workbench, run the local Herbie helper and compare the proposed rewrite with the original over the tested inputs. The web example shows the editor without the external solver.

![Herbie in the Calculators section](screen:tool-herbie)

## Geometry

Pick a shape and edit its dimensions. Compare area and perimeter as the drawing changes. For a construction, switch to **CAD sketch**, place points and add constraints. See [sketch gestures and export](../calculator-design-user.md#geometry--cad-sketch).

![Geometry in the Calculators section](screen:tool-geometry)
