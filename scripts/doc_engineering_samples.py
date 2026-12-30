"""Small offline linker and FPGA examples with inert placeholder payloads."""
import struct


def engineering_examples(sample):
    sample('linker-map', 'Weather station.map').write_bytes(b"""Memory Configuration

Name             Origin             Length             Attributes
FLASH            0x08000000         0x00010000         xr
RAM              0x20000000         0x00004000         rw

Linker script and memory map

.vectors         0x08000000        0x100
                 0x08000000        vector_table
.text            0x08000100       0x5200
                 0x08000100        reset_handler
                 0x08000800        read_thermistor
                 0x08003000        update_display
.rodata          0x08005300       0x1100
                 0x08005300        temperature_curve
.data            0x20000000        0x800 load address 0x08006400
                 0x20000000        calibration
.bss             0x20000800       0x1800
                 0x20000800        sample_history
.stack           0x20003800        0x800

Cross Reference Table

Symbol                          File
read_thermistor                 sensor.o
                                main.o
update_display                  display.o
                                main.o
""")

    header = bytearray(b'\x00\x09' + b'\x0f\xf0' * 4 + b'\x00\x00\x01')
    fields = (b'weather;UserID=0X00000001', b'7a35tcpg236', b'2025/03/12', b'14:22:18')
    for tag, value in zip(b'abcd', fields):
        header += struct.pack('>BH', tag, len(value) + 1) + value + b'\0'
    sample('bit', 'Weather station.bit').write_bytes(header + b'e' + struct.pack('>I', 128) + bytes(128))

    packets = [(1, b'Quartus Prime\0'), (2, b'5CSEMA4U23C6\0'),
               (3, b'Weather station\0'), (17, bytes(128))]
    sof = struct.pack('<4sII', b'SOF\0', 0, len(packets))
    for key, value in packets:
        sof += struct.pack('<HI', key, len(value)) + value
    sample('sof', 'Sensor hub.sof').write_bytes(sof)

    sample('svf', 'Sensor scan.svf').write_bytes(b"""! Example scan sequence
FREQUENCY 1E6 HZ;
STATE RESET IDLE;
ENDIR IDLE;
ENDDR IDLE;
SIR 8 TDI (01);
SDR 32 TDI (00000000) TDO (12345679) MASK (0FFFFFFF);
RUNTEST 16 TCK;
SIR 8 TDI (02);
SDR 16 TDI (00FF);
STATE RESET;
""")
