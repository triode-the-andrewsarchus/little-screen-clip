# Harness overview

```wireviz
# Preview harness; preserve this source exactly.
connectors:
  INPUT:
    pins: ["01", 2, 3]
    pinlabels: [RETURN, POWER, DATA]
    type: Sensor input
  OUTPUT:
    pincount: 3
    pinlabels: [RETURN, POWER, DATA]
cables:
  LOOM:
    colors: [BK, RD, GNYE]
    wirelabels: [Ground, Supply, Signal]
    shield: true
connections:
  - - INPUT: ["01", 2, 3]
    - LOOM: [1-3]
    - OUTPUT: [3-1]
  - - INPUT: RETURN
    - LOOM: s
```

Open a WireViz document in Files and choose **Harness Maker** for graphical editing. See the [hardware guide](../../Workbench/hardware-user.md) for the parts library, assembly sheets and test plan.

In the preview above, the three wires reverse order at OUTPUT. Follow the
separate crossings from the cable to the pins. In Files, select a pin or
wire to highlight its connections and check the pin numbers at both ends.

In [Microphone](mic.wireviz), open **Wiring**, press Ctrl+F and type
`cold J2` to isolate the white wire and its terminations. Select the row to
inspect both ends. Open **Test** to see the matching probe pair. When
the file has no confirmed housing, the checklist identifies pins by name.
Confirm the parts in **Properties** to show the contact locations.

Try the [microphone cable](mic.wireviz), [insert cable](insert.wireviz), [branched sensor loom](sensors.wireviz) or [peripheral bundle](power.wireviz). The Workbench example menu adds part bindings to these illustrative circuits.
