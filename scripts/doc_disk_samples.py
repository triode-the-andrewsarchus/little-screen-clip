"""Small reproducible, inert disk and installer inventories for the Files guide."""

import plistlib
import struct
import zlib
from uuid import UUID


def atlas_volume():
    """A 64 KiB FAT12 volume with three one-cluster files."""
    image = bytearray(128 * 512)
    struct.pack_into('<3s8sHBHBHHBHHHII3BI11s8s', image, 0, b'\xeb\x3c\x90', b'ATLAS   ',
                     512, 1, 1, 2, 16, 128, 0xf8, 1, 32, 2, 0, 0, 0x80, 0, 0x29,
                     0x12345678, b'ATLAS      ', b'FAT12   ')
    image[510:512] = b'\x55\xaa'
    for i in (512, 1024):
        image[i:i+8] = bytes.fromhex('f8 ff ff ff ff ff ff 0f')
    struct.pack_into('<11sB', image, 1536, b'ATLAS      ', 8)
    for i, (name, data) in enumerate((
        (b'README  TXT', b'Atlas field notes\r\n'),
        (b'TIDES   CSV', b'pier,depth\r\nNorth,12\r\nEast,16\r\n'),
        (b'ROUTES  TXT', b'Harbor to lighthouse via the north pier\r\n'),
    )):
        struct.pack_into('<11sB14xHI', image, 1536 + 32 * (i + 1), name, 32, i + 2, len(data))
        image[2048 + 512*i:2048 + 512*i + len(data)] = data
    return image


def udif(volume):
    """Single zlib run, its XML block map and a version 4 UDIF trailer."""
    compressed = zlib.compress(volume)
    sectors = len(volume) // 512
    table = bytearray(204)
    struct.pack_into('>4sIQQQII', table, 0, b'mish', 1, 0, sectors, 0, sectors, 0)
    struct.pack_into('>III', table, 64, 2, 32, zlib.crc32(volume))
    struct.pack_into('>I', table, 200, 2)
    table.extend(struct.pack('>II4Q', 0x80000005, 0, 0, sectors, 0, len(compressed)))
    table.extend(struct.pack('>II4Q', 0xffffffff, 0, sectors, 0, len(compressed), 0))
    block = {'ID': '0', 'Attributes': '0x0050', 'Name': 'Atlas (DOS_FAT_12 : 0)', 'Data': bytes(table)}
    xml = plistlib.dumps({'resource-fork': {'blkx': [block]}})
    tail = bytearray(512)
    struct.pack_into('>4sIII16xQ', tail, 0, b'koly', 4, 512, 1, len(compressed))
    struct.pack_into('>II', tail, 56, 1, 1)
    struct.pack_into('>III', tail, 80, 2, 32, zlib.crc32(compressed))
    struct.pack_into('>QQ', tail, 216, len(compressed), len(xml))
    struct.pack_into('>III', tail, 352, 2, 32, zlib.crc32(table[72:76]))
    struct.pack_into('>IQ', tail, 488, 2, sectors)
    return compressed + xml + tail


def installer_tables():
    """Only database records. There are no install actions or executable payloads."""
    strings = {}
    refs = {}

    def ref(value):
        refs[value] = refs.get(value, 0) + 1
        return strings.setdefault(value, len(strings) + 1)

    def table(rows):
        return b''.join(struct.pack('<H', ref(v)) if isinstance(v, str) else v
                        for column in zip(*rows) for v in column)

    zero = bytes(2)
    streams = {
        'Property': table([('ProductName', 'Atlas Field Notes'), ('Manufacturer', 'Harbor Survey'),
                           ('ProductVersion', '1.3.0')]),
        'Directory': table([('TARGETDIR', zero, 'SourceDir'), ('AtlasDir', 'TARGETDIR', 'Atlas')]),
        'Component': table([('AtlasFiles', zero, 'AtlasDir', struct.pack('<H', 0x8000), zero, 'Guide')]),
        'File': table([(key, 'AtlasFiles', name, struct.pack('<I', 0x80000000 + size),
                        zero, zero, zero, struct.pack('<H', 0x8000 + index))
                       for index, (key, name, size) in enumerate((
                           ('Guide', 'GUIDE.TXT|Field guide.txt', 1472),
                           ('Survey', 'TIDES.CSV|Tide readings.csv', 9600)), 1)]),
    }
    streams['_Tables'] = table([(key,) for key in streams])
    streams['_StringPool'] = struct.pack('<I', 1252) + b''.join(
        struct.pack('<HH', len(s), refs[s]) for s in strings)
    streams['_StringData'] = ''.join(strings).encode('ascii')
    return streams


def table_name(name):
    # MSI packs two six-bit characters into each UTF-16 code unit.
    alphabet = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._'
    digits = [alphabet.index(c) for c in name]
    if len(digits) % 2:
        digits.append(64)
    return '\u4840' + ''.join(chr(0x3800 + low + high * 64) for low, high in zip(digits[::2], digits[1::2]))


def atlas_installer():
    """CFB v3 with one FAT, two directory sectors, one mini-FAT and short streams."""
    end = 0xfffffffe
    free = 0xffffffff
    header = bytearray(512)
    header[:8] = bytes.fromhex('d0cf11e0a1b11ae1')
    struct.pack_into('<5H6x9I', header, 24, 62, 3, 0xfffe, 9, 6,
                     0, 1, 1, 0, 4096, 3, 1, end, 0)
    header[80:] = b'\xff' * (512 - 80)
    directory = bytearray(1024)
    mini = bytearray()
    chains = []

    def entry(i, name, sector, length, left=free, right=free):
        raw = (name + '\0').encode('utf-16-le')
        struct.pack_into('<64sHBBIII', directory, i * 128, raw, len(raw), 2 if i else 5,
                         1, left, right, free if i else 4)
        struct.pack_into('<IQ', directory, i * 128 + 116, sector, length)

    tables = [(table_name(k), v) for k, v in installer_tables().items()]
    tables.sort(key=lambda t: (len(t[0]), t[0]))
    for i, (name, data) in enumerate(tables, 1):
        step = (i & -i) // 2  # balanced tree of seven streams
        entry(i, name, len(chains), len(data), i - step if step else free, i + step if step else free)
        chunks = (len(data) + 63) // 64
        mini.extend(data.ljust(chunks * 64, b'\0'))
        chains.extend([*range(len(chains) + 1, len(chains) + chunks), end])
    entry(0, 'Root Entry', 4, len(mini))
    directory[80:96] = UUID('000c1084-0000-0000-c000-000000000046').bytes_le
    mini.extend(bytes(-len(mini) % 512))
    fat = [0xfffffffd, 2, end, end, *range(5, 4 + len(mini)//512), end]

    def sector(items):
        return struct.pack(f'<{len(items)}I', *items).ljust(512, b'\xff')

    return header + sector(fat) + directory + sector(chains) + mini


def disk_examples(sample):
    volume = atlas_volume()
    sample('installer', 'Atlas.msi').write_bytes(atlas_installer())
    sample('disk-image', 'Atlas.img').write_bytes(volume)
    sample('apple-disk', 'Atlas.dmg').write_bytes(udif(volume))
