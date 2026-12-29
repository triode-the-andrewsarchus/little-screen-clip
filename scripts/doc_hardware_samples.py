"""Small, self-contained device descriptions for the hardware guides."""

import base64


BOARD = b"""/dts-v1/;

/ {
    model = "Tidepool logger";
    compatible = "little,tidepool";
    #address-cells = <1>;
    #size-cells = <1>;

    xtal: clock {
        compatible = "fixed-clock";
        #clock-cells = <0>;
        clock-frequency = <24000000>;
    };

    soc {
        compatible = "simple-bus";
        #address-cells = <1>;
        #size-cells = <1>;
        ranges;

        uart0: serial@40001000 {
            compatible = "ns16550a";
            reg = <0x40001000 0x100>;
            clocks = <&xtal>;
            status = "okay";
        };
        timer@40002000 {
            compatible = "little,timer";
            reg = <0x40002000 0x40>;
            clocks = <&xtal>;
        };
    };
};
"""

SENSOR = b"""/ {
    logger {
        compatible = "little,recorder";
        serial = <&uart0>;
        sample-rate = <48000>;
    };
};

&uart0 {
    current-speed = <115200>;
    status = "okay";
};
"""

TIMER = b"""<?xml version="1.0" encoding="UTF-8"?>
<device schemaVersion="1.3">
  <name>Tidepool</name><version>1.0</version><description>Sensor logger</description>
  <addressUnitBits>8</addressUnitBits><width>32</width>
  <size>32</size><access>read-write</access><resetValue>0x0</resetValue>
  <peripherals>
    <peripheral>
      <name>TIMER</name><description>Sampling timer</description>
      <baseAddress>0x40002000</baseAddress>
      <addressBlock><offset>0</offset><size>0x40</size><usage>registers</usage></addressBlock>
      <registers>
        <register>
          <name>CONTROL</name><description>Start and configure the counter</description>
          <addressOffset>0x0</addressOffset>
          <fields>
            <field>
              <name>ENABLE</name><description>Start counting</description>
              <bitOffset>0</bitOffset><bitWidth>1</bitWidth>
            </field>
            <field>
              <name>MODE</name><description>Reload behavior</description>
              <bitRange>[3:1]</bitRange>
              <enumeratedValues>
                <enumeratedValue><name>Single</name><value>0</value></enumeratedValue>
                <enumeratedValue><name>Repeat</name><value>1</value></enumeratedValue>
              </enumeratedValues>
            </field>
            <field>
              <name>DIVIDER</name><description>Clock divisor minus one</description>
              <lsb>8</lsb><msb>15</msb>
            </field>
          </fields>
        </register>
        <register>
          <name>COUNT</name><description>Elapsed clock cycles</description>
          <addressOffset>0x4</addressOffset><access>read-only</access>
          <fields>
            <field><name>VALUE</name><bitRange>[31:0]</bitRange></field>
          </fields>
        </register>
      </registers>
    </peripheral>
  </peripherals>
</device>
"""

# BOARD compiled once with dtc -I dts -O dtb, keeping docs builds tool-independent.
BLOB = base64.b64decode(
    "0A3+7QAAAnIAAAA4AAACCAAAACgAAAARAAAAEAAAAAAAAABqAAAB0AAAAAAAAAAAAAAAAAAAAAAAAAABAAAAAAAA"
    "AAMAAAAQAAAAAFRpZGVwb29sIGxvZ2dlcgAAAAADAAAAEAAAAAZsaXR0bGUsdGlkZXBvb2wAAAAAAwAAAAQAAAAR"
    "AAAAAQAAAAMAAAAEAAAAIAAAAAEAAAABY2xvY2sAAAAAAAADAAAADAAAAAZmaXhlZC1jbG9jawAAAAADAAAABAAA"
    "ACwAAAAAAAAAAwAAAAQAAAA5AW42AAAAAAMAAAAEAAAASQAAAAEAAAACAAAAAXNvYwAAAAADAAAACwAAAAZzaW1w"
    "bGUtYnVzAAAAAAADAAAABAAAABEAAAABAAAAAwAAAAQAAAAgAAAAAQAAAAMAAAAAAAAAUQAAAAFzZXJpYWxANDAw"
    "MDEwMDAAAAAAAwAAAAkAAAAGbnMxNjU1MGEAAAAAAAAAAwAAAAgAAABYQAAQAAAAAQAAAAADAAAABAAAAFwAAAAB"
    "AAAAAwAAAAUAAABjb2theQAAAAAAAAACAAAAAXRpbWVyQDQwMDAyMDAwAAAAAAADAAAADQAAAAZsaXR0bGUsdGlt"
    "ZXIAAAAAAAAAAwAAAAgAAABYQAAgAAAAAEAAAAADAAAABAAAAFwAAAABAAAAAgAAAAIAAAACAAAACW1vZGVsAGNv"
    "bXBhdGlibGUAI2FkZHJlc3MtY2VsbHMAI3NpemUtY2VsbHMAI2Nsb2NrLWNlbGxzAGNsb2NrLWZyZXF1ZW5jeQBw"
    "aGFuZGxlAHJhbmdlcwByZWcAY2xvY2tzAHN0YXR1cwA="
)


def hardware_examples(sample):
    sample("dts", "tidepool.dts").write_bytes(BOARD)
    sample("dtsi", "sensor.dtsi").write_bytes(SENSOR)
    sample("dtb", "tidepool.dtb").write_bytes(BLOB)
    sample("svd", "timer.svd").write_bytes(TIMER)
