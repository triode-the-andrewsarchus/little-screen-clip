"""The same sparse sensor calibration table in three firmware formats."""
import struct


def _intel(address, kind, payload=b''):
    data = struct.pack('>BHB', len(payload), address, kind) + payload
    return b':%s%02X\n' % (data.hex().upper().encode(), -sum(data) & 255)


def _motorola(kind, width, address, payload=b''):
    body = address.to_bytes(width, 'big') + payload
    data = bytes([len(body) + 1]) + body
    return b'S%d%s%02X\n' % (kind, data.hex().upper().encode(), ~sum(data) & 255)


def firmware_examples(sample):
    spans = [
        (0x2000, b'Coast station 04' + b'Calibration v1.0'),
        (0x2080, struct.pack('<32H', *(100 + 10 * n for n in range(32)))),
        (0x2100, struct.pack('<16h', *range(-8, 8))),
        (0x2140, b'Temperature     Pressure        Humidity        '),
    ]
    records = [(start + n, data[n:n + 16]) for start, data in spans
               for n in range(0, len(data), 16)]
    intel = b''.join(_intel(address, 0, data) for address, data in records)
    intel += _intel(0, 5, struct.pack('>I', spans[0][0])) + _intel(0, 1)
    base = sample('hex', 'Coast station.hex')
    base.write_bytes(intel)

    for ext, width in [('srec', 4), ('s19', 2), ('s28', 3), ('s37', 4)]:
        lines = [_motorola(0, 2, 0, b'Coast station')]
        lines.extend(_motorola(width - 1, width, addr, data) for addr, data in records)
        lines.append(_motorola(5, 2, len(records)))
        lines.append(_motorola(11 - width, width, spans[0][0]))
        sample(ext, 'Coast station.' + ext).write_bytes(b''.join(lines))

    blocks = [struct.pack('<8I476sI', 0x0A324655, 0x9E5D5157, 0, address,
                          len(data), n, len(spans), 0, data, 0x0AB16F30)
              for n, (address, data) in enumerate(spans)]
    packed = b''.join(blocks)
    sample('uf2', 'Coast station.uf2').write_bytes(packed)
    base.with_name('Same data.uf2').write_bytes(packed)
    revised = bytearray(packed.replace(b'Calibration v1.0', b'Calibration v1.1'))
    struct.pack_into('<H', revised, 512 + 32 + 20, 230)
    base.with_name('Revised.uf2').write_bytes(revised)


def binary_example(sample):
    # Repeated text, erased blocks, a ramp and a constant calibration value.
    data = (b'Coast station v1.1\r\n' * 96 + bytes(1024) + bytes(range(256)) * 12
            + b'\xff' * 1536 + b'\x10\x00' * 640)
    sample('binary', 'sensor.bin').write_bytes(data)
