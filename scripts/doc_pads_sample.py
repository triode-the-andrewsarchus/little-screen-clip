"""Synthetic PADS SDB records for the preview guide, with no external libraries."""
from struct import pack, pack_into


def pads_example(sample):
    unit = 1_500_000
    directory = bytearray(6 + 75 * 16)
    pack_into('<HHH', directory, 0, 0xff00, 0x2027, 2)
    pack_into('<II', directory, 26, 75, 75 * 16)
    body = bytearray()

    def section(index, *rows, header=0):
        data = b''.join(rows)
        pack_into('<II', directory, 10 + index * 16, len(rows), len(data) - header)
        body.extend(data)

    def record(size, fields):
        row = bytearray(size)
        for offset, value in fields.items():
            pack_into('<i', row, offset, value)
        return row

    def rectangle(x, y, w, h):
        return [(x, y), (x+w, y), (x+w, y+h), (x, y+h), (x, y)]

    # Board contour and a reusable six-pin header decal.
    section(3, bytes(56))
    section(4, record(64, {0: unit*2, 4: unit, 28: 0x02fe}))
    section(10, record(112, {0: 1, 92: 1, 96: 1}),
            record(112, {0: 1, 76: 1, 80: 5, 92: 1, 96: 2}))
    section(11, *[record(20, {0: unit//6, 4: 5, 8: 1}) for _ in range(2)])
    corners = rectangle(0, 0, 40, 24) + rectangle(-2, -9, 4, 18)
    section(12, *(pack('<iii', x*unit, y*unit, -1) for x, y in corners))
    section(14, record(112, {64: 65534, 72: 6, 76: 1, 88: 1}))
    section(15, *(record(36, {4: (3*i-7)*unit - unit//2}) for i in range(6)))
    section(16, bytes(8))
    headers = []
    for side, x in enumerate([4, 36]):
        part = record(112, {16: x*unit, 20: 12*unit + unit//2, 28: side, 48: 65534})
        part[:2] = [b'J1', b'J2'][side]
        headers.append(part)
    section(22, *headers)
    section(23, *(pack('<32x392s', name) for name in
                  [b'GND', b'RX', b'TX', b'SCL', b'SDA', b'VCC']))

    # One node page, with three paths on each side.
    section(25, bytes(186) + pack('<H', 1))
    section(26, pack('<III', 112, 112 + 6*56, 0))
    section(27, pack('<I', 3), pack('<I', 3))
    section(29, *(pack('<I', 112 + 56*i) for i in range(6)))

    # Saved ground pour on the bottom. The second record is its filled island.
    zone = record(88, {16: 1, 64: 1})
    island = record(88, {0: 1, 4: 5, 12: -2, 16: -1, 20: -2, 64: 1})
    zone[87], island[87] = 50, 51
    section(52, zone, island)
    section(53, *[pack('<III2Bxx', 5, 0, 0, 50, 2) for _ in range(2)])
    section(54, *(pack('<ii', x*unit, y*unit) for x, y in rectangle(1, 1, 38, 5)*2))
    section(61, *(pack('<III', 0, 0, 0x800000) for _ in range(6)))
    section(62, *(record(48, {4: unit//8, 20: 3}) for _ in range(6)))
    section(63, pack('<H', 0), pack('<H', 1))
    cells = []
    for i in (1, 2, 5, 0, 3, 4):
        y = 5 + 3*i
        mid = y + (1 if i >= 3 else -1)
        cells.extend([(4, y, 9+i), (10+i, mid, 30-i), (31-i, y, 36)])
    section(64, *(pack('<iii', a*unit, b*unit, c*unit) for a, b, c in cells))
    section(69, bytes(152), record(152, {8: 1, 44: 1}),
            record(152, {8: 1, 44: 1}) + bytes(12), header=12)
    section(71, bytes(4))
    body.extend(b'\0\0\0\0\x08PowerSYS\0\0')
    end = len(directory) + len(body)
    body.extend(b'\0\0\0\0{2FE18320-6448-11d1-A412-000000000000}')
    sample('pads', 'Bridge.pcb').write_bytes(directory + body + pack('<I', end))
