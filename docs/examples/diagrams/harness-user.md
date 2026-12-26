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

Try the [microphone cable](mic.wireviz), [insert cable](insert.wireviz), [branched sensor loom](sensors.wireviz) or [peripheral bundle](power.wireviz). The Workbench example menu adds part bindings to these illustrative circuits.
