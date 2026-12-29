"""Offline guide examples. No payload files, tracker requests or external paths."""
import hashlib
import struct


def survey_disc():
    # A sparse v5 CHD. Eight empty raw data sectors per hunk, two tracks.
    tracks = (600, 424)
    hunks = sum(tracks) // 8
    metadata = 124 + 4 * hunks
    header = struct.pack('>8sII16xQQQII60x', b'MComprHD', 124, 5, sum(tracks) * 2448,
                         124, metadata, 2448 * 8, 2448)
    data = bytearray(header + bytes(4 * hunks))
    for number, count in enumerate(tracks, 1):
        text = (f'TRACK:{number} TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:{count} '
                'PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0').encode()
        after = len(data) + 16 + len(text) if number < len(tracks) else 0
        data += struct.pack('>4sIQ', b'CHT2', 0x01000000 + len(text), after) + text
    return data


def bencode(value):
    if isinstance(value, int):
        return b'i%d' % value + b'e'
    if isinstance(value, list):
        return b'l' + b''.join(map(bencode, value)) + b'e'
    if isinstance(value, dict):
        return b'd' + b''.join(bencode(k) + bencode(v) for k, v in sorted(value.items())) + b'e'
    data = value.encode() if isinstance(value, str) else value
    return b'%d:' % len(data) + data


def atlas_torrent():
    members = [
        ('Charts/Harbor.xyz', b'1 2 3\n' * 12000),
        ('Charts/Estuary.xyz', b'2 3 4\n' * 6400),
        ('Logbook.txt', b'Clear skies\n' * 9000),
        ('Stations/North.csv', b'023,1.21\n' * 18000),
        ('Stations/West.csv', b'012,0.98\n' * 5000),
    ]
    files = [{'length': len(data), 'path': name.split('/')} for name, data in members]
    raw = b''.join(data for _, data in members)
    step = 16384
    pieces = b''.join(hashlib.sha1(raw[i:i+step]).digest() for i in range(0, len(raw), step))
    return bencode({'announce': 'https://tracker.invalid/announce',
                    'comment': 'Offline survey example', 'created by': 'Atlas team',
                    'creation date': 1735689600,
                    'info': {'files': files, 'name': 'Coast survey',
                             'piece length': step, 'pieces': pieces}})


def storage_examples(sample):
    sample('chd', 'Survey disc.chd').write_bytes(survey_disc())
    sample('torrent', 'Coast survey.torrent').write_bytes(atlas_torrent())
