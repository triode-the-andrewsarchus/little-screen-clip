"""Small owned inputs for Files. No samples are taken from the user's desktop."""
import json
import math
from pathlib import Path
import shutil
import struct
import wave
from zipfile import ZipFile
import zlib

import ui_acceptance_fixtures as fixtures


ROOT = Path(__file__).resolve().parents[1]
CORE = ROOT / 'crates/little-clip-core/tests/fixtures'
FILES = ROOT / 'crates/clip-file-manager/tests/fixtures'
SCENES = ROOT / 'crates/little-clip-scene/tests/fixtures'
DIAGRAMS = ROOT / 'docs/examples/diagrams'

SAMPLES = {
    'subtitles': CORE / 'subtitles/sample.vtt',
    'video': CORE / 'video/playback-colors.mp4',
    'instruments': CORE / 'multisample/harbor.sf2',
    'codecs': CORE / 'panels.jxl',
    'layers': CORE / 'layered.kra',
    'raw': CORE / 'raw/oriented-preview.dng',
    'fonts': FILES / 'fonts/latin.woff',
    'embroidery': CORE / 'embroidery/Wildflower.dst',
    'handwriting': CORE / 'notebooks/xournal/load/pages.xopp',
    'notebook': FILES / 'notebooks/sample.ipynb',
    'books': CORE / 'ebooks/journey.epub',
    'email': CORE / 'email/harbor.eml',
    'calendar': CORE / 'calendar/harbor.ics',
    'database': FILES / 'database/harbor.sqlite',
    'markdown': FILES / 'markdown/harbor.md',
    'gaussian': SCENES / 'packed.compressed.ply',
    'toolpath': CORE / 'gcode/frame.gcode',
    'maps': CORE / 'geography/harbor.gpx',
    'orbits': ROOT / 'docs/examples/solar-system/Example-orbit.csv',
    'spice': CORE / 'eda/trusted_rc.cir',
    'drawings': DIAGRAMS / 'pipeline.pikchr',
    'graphs': DIAGRAMS / 'pipeline.mermaid',
    'bpmn': DIAGRAMS / 'order.bpmn',
    'timing': DIAGRAMS / 'spi.json5',
    'editors': DIAGRAMS / 'drawing.excalidraw',
    'wiring': DIAGRAMS / 'harness.wireviz',
    'uml': DIAGRAMS / 'sequence.puml',
    'schema': DIAGRAMS / 'schema.dbml',
    'bytefield': DIAGRAMS / 'packet.bytefield',
    'charts': DIAGRAMS / 'native-vega-lite.vl.json',
    'blockdiag': DIAGRAMS / 'pipeline.blockdiag',
    'tex': DIAGRAMS / 'native-tikz.tikz',
}

TEXT = {
    'text': ('harbor.txt', ''.join(f'Crossing {i:02d}    Pier {i % 4 + 1}    {6+i//4:02d}:{15*(i%4):02d}    '
                                  + ('Boarding' if i < 4 else 'Scheduled') + '\n' for i in range(36))),
    'sheet': ('departures.csv', 'Time,Pier,Destination,Seats\n06:00,4,Cove,32\n06:20,1,Point,18\n06:30,3,Inlet,12\n07:00,4,Cove,24\n'),
    'office': ('departure.rtf', r'{\rtf1\ansi\b Harbor timetable\b0\par Departure from Pier 4 at 06:00.\par Return at 14:30.}'),
    'materials': ('enamel.mtl', ''.join(f'newmtl {name}\nKd {color}\nNs 28\n\n' for name, color in
                                        [('Jade','0.1 0.8 0.6'),('Amber','1 0.5 0.03'),('Marine','0.1 0.3 0.8')])),
    'gerber': ('signals.ger', 'G04 Signal layer*\n%FSLAX24Y24*%\n%MOMM*%\n%ADD10C,0.60*%\nD10*\nX10000Y10000D02*\nX90000Y10000D01*\nX180000Y100000D01*\nX250000Y100000D01*\nM02*\n'),
    'plot': ('outline.hpgl', 'IN;SP1;PU100,100;PD100,700,900,700,900,100,100,100;PU300,300;PD700,500;PU;SP0;'),
    'kicad': ('supply.kicad_pcb', '(kicad_pcb (version 20240108) (layers (0 "F.Cu" signal) (44 "Edge.Cuts" user)) (net 1 "VCC") (gr_rect (start 0 0) (end 20 10) (layer "Edge.Cuts")) (segment (start 2 2) (end 12 2) (width 0.3) (layer "F.Cu") (net 1)))'),
    'scope': ('oscillator.csv', 'X,CH1,CH4,Start,Increment,\r\nSequence,Volt,Ampere,-0.005,2e-6\r\n' +
              ''.join(f'{i},{math.sin(i/23):.5f},{math.cos(i/49):.5f}\r\n' for i in range(1024))),
    'touchstone': ('notch.s1p', '# MHz S DB R 50\n' + ''.join(
        f'{i} {-2 - 26 * math.exp(-((i-500)/75)**2):.4f} {i/5}\n' for i in range(1,1000,5))),
    'logic': ('clock.vcd', '$timescale 1 ns $end\n$scope module counter $end\n$var wire 1 ! clk $end\n$var wire 1 @ data $end\n$upscope $end\n$enddefinitions $end\n' +
              ''.join(f'#{i*25}\n{i%2}!\n{(i//5)%2}@\n' for i in range(100))),
    'can': ('frames.candump', ''.join(f'({1+i/100:.6f}) can0 {120+i%3:03X}#FF{(i*3)%256:02X}0012\n' for i in range(72))),
    'infrared': ('pulses.ir', 'Filetype: IR signals file\nVersion: 1\nname: Test\ntype: raw\nfrequency: 38000\nduty_cycle: 0.33\ndata: ' + '200 150 300 250 ' * 16 + '\n'),
    'tags': ('label.nfc', 'Filetype: Flipper NFC device\nVersion: 4\nDevice type: Mifare Classic\nUID: 00 12 34 56\nMifare Classic type: 4K\nATQA: 00 04\nBlock 143: 00 01 02 03 04 05 ?? XX 08 09 0A 0B 0C 0D 0E 0F\n'),
    'onewire': ('sample.ibtn', 'Filetype: Flipper iButton key\nVersion: 2\nProtocol: DS1992\nRom Data: 08 00 00 00 00 00 00 3D\nSram Data: 42 65 6E 63 68 00\n'),
    'radio': ('channels.csv', 'Location,Name,Frequency,Duplex,Offset,Mode,rToneFreq\n1,North,145.125000,-,0.6,FM,88.5\n2,South,145.225000,-,0.6,FM,88.5\n'),
    'flowgraph': ('filter.grc', """options:
  parameters: {id: example, title: 'Filter graph'}
blocks:
- {name: source, id: analog_sig_source_x}
- {name: filter, id: low_pass_filter}
- {name: sink, id: blocks_null_sink}
connections:
- [source, '0', filter, '0']
- [filter, '0', sink, '0']
metadata: {grc_version: '3.10.12', file_format: 2}
"""),
}


def recording():
    """Build a short JLS v1 ADC recording, following the core reader's fixture."""
    data = bytearray(32)

    def tag(kind, payload=b''):
        start = len(data)
        data.extend(struct.pack('<3sxI', kind, len(payload)) + payload)
        data.extend(bytes((-len(data)-4) % 8))
        data.extend(struct.pack('<I', zlib.crc32(data[start:])))
        return start

    count = 1024
    tag(b'MJS', json.dumps(dict(type='config', data_format='raw', sampling_frequency=2000,
                                samples_per_block=count, samples_per_tlv=count, samples_per_reduction=2)).encode())
    groups = [tag(b'CLS', bytes(12)), tag(b'CLS', bytes(12))]
    tag(b'ABN', b''.join(struct.pack('<HH', int(200+100*math.sin(i/24)) << 2, 400 << 2) for i in range(count)))
    for start in reversed(groups):
        struct.pack_into('<Q', data, start+8, tag(b'CLE'))
        struct.pack_into('<I', data, start+20, zlib.crc32(data[start:start+20]))
    tag(b'MJS', json.dumps(dict(type='footer', size=count)).encode())
    tag(b'END')
    data[:16] = b'\xd3tagfmt \r\n \n  \x1a\x1c'
    struct.pack_into('<Q3xB', data, 16, len(data), 1)
    struct.pack_into('<I', data, 28, zlib.crc32(data[:28]))
    return data


def rack():
    modules = ['MIDIToCVInterface', 'VCO', 'VCF', 'VCA-1', 'AudioInterface2']
    return json.dumps(dict(version='2.6.0', modules=[
        dict(id=i, pos=[10*i, 0], plugin='Core' if i in (0,4) else 'Fundamental', model=model)
        for i, model in enumerate(modules)], cables=[
            dict(id=i, outputModuleId=i, outputId=0, inputModuleId=i+1, inputId=0, color='#ff9950')
            for i in range(4)]))


def samples(root):
    """Create a private directory per strip, including any paired sidecars."""
    paths = {}

    def sample(key, name):
        path = root / key / name
        path.parent.mkdir(parents=True, exist_ok=True)
        paths[key] = path
        return path

    for key, source in SAMPLES.items():
        shutil.copyfile(source, sample(key, source.name))
    for key, (name, source) in TEXT.items():
        sample(key, name).write_text(source)
    for key, name, build in [
        ('midi', 'music-24-track.mid', fixtures.dense_midi_fixture),
        ('raster', 'image-exif.tiff', fixtures.exif_tiff_fixture),
        ('svg', 'image-simple.svg', fixtures.svg_fixture),
        ('mesh', 'model-simple.stl', fixtures.stl_fixture),
    ]:
        build(sample(key, name).parent)
    fixtures.pdf_fixture(sample('pdf', 'schedule.pdf').parent, 8, 'schedule.pdf')
    # A windowed frequency sweep gives selections a visible amplitude envelope.
    with wave.open(str(sample('audio', 'sweep.wav')), 'wb') as stream:
        stream.setparams((1, 2, 16000, 0, 'NONE', ''))
        stream.writeframes(b''.join(struct.pack('<h', int(26000 * math.sin(i * (.04 + i / 110000)) *
                                                          (0.15 + .85 * math.sin(i/5000)**2))) for i in range(64000)))
    sample('rack', 'filter.vcv').write_text(rack())
    sample('binary', 'ramp.bin').write_bytes(bytes(range(256)) * 10)
    sample('system', 'null').write_bytes(b'')
    sample('power', 'sensor.jls').write_bytes(recording())
    sample('analysis', 'clock.clip-analysis').with_suffix('.vcd').write_text(TEXT['logic'][1])
    paths['gerber'].with_stem('revised').write_text(TEXT['gerber'][1].replace('X90000', 'X30000'))
    header, *points = TEXT['touchstone'][1].splitlines()
    shifted = [f'{int(freq) + 45} {values}' for freq, values in (row.split(' ', 1) for row in points)]
    paths['touchstone'].with_stem('revised').write_text('\n'.join([header, *shifted, '']))
    sample('iq', 'pulse.sigmf-meta').write_text(json.dumps({
        'global': {'core:datatype': 'cf32_le', 'core:version': '1.0.0', 'core:sample_rate': 8000},
        'captures': [{'core:sample_start': 0, 'core:frequency': 1000000}], 'annotations': []}))
    paths['iq'].with_suffix('.sigmf-data').write_bytes(b''.join(
        struct.pack('<ff', math.cos(i/3), math.sin(i/3)) for i in range(4096)))
    # Offline synthetic frames. The example never opens a network interface.
    sample('packets', 'activity.pcap').write_bytes(struct.pack('<IHHIIII', 0xa1b2c3d4, 2, 4, 0, 0, 65535, 1)
        + b''.join(struct.pack('<IIII', 1, i*10000, n, n) + bytes(n)
                   for i in range(96) for n in [60 + (i*73) % 800]))
    pixels = bytes(int(255 * math.exp(-((x-32)**2+(y-32)**2)/360)) for y in range(64) for x in range(64))
    sample('brushes', 'soft.gbr').write_bytes(struct.pack('>5I4sI', 33, 2, 64, 64, 1, b'GIMP', 25) + b'Soft\0' + pixels)
    image = b''.join(bytes((x*3, y*4, 150, 255)) for y in range(64) for x in range(80))
    sample('blender', 'surface.blend').write_bytes(
        b'BLENDER-v300TEST' + struct.pack('<I16xII', len(image)+8, 80, 64) + image)
    world = sample('minecraft', 'level.dat')
    shutil.copyfile(CORE / 'minecraft/level.dat', world)
    shutil.copytree(CORE / 'minecraft/region', world.parent / 'region', dirs_exist_ok=True)
    directory = sample('folders', 'Harbor')
    directory.mkdir(exist_ok=True)
    with ZipFile(sample('archives', 'Harbor.zip'), 'w') as archive:
        for key in ('raster', 'text', 'sheet'):
            source = paths[key]
            shutil.copyfile(source, directory / source.name)
            archive.write(source, source.name)
    return paths


def photo_collection(folder):
    """A small set with repeated subjects, varied shapes and fictional GPS tags."""
    from PIL import Image, ImageDraw

    folder.mkdir()
    for i in range(24):
        w, h = [(600, 400), (320, 480), (400, 400), (720, 340)][i % 4]
        sky, sun, ridge, sea = [
            ('#285181', '#f9db87', '#4f7ca1', '#19374c'),
            ('#ec9671', '#fff4ae', '#9e5261', '#4e3751'),
            ('#9bd7cc', '#ffedab', '#367874', '#12434b'),
            ('#afa4ce', '#fcd4af', '#686496', '#2e3459'),
        ][i // 6]
        photo = Image.new('RGB', (w, h), sky)
        draw = ImageDraw.Draw(photo)
        x, y, r = w * (i % 6 + 1) / 7, h * .33, min(w, h) * .14
        draw.ellipse((x-r, y-r, x+r, y+r), fill=sun)
        draw.polygon([(0, h), (0, h*.54), (w*.3, h*.38), (w*.54, h*.66),
                      (w*.8, h*.49), (w, h*.6), (w, h)], fill=ridge)
        draw.rectangle((0, h*.7, w, h), fill=sea)
        for row in range(6):
            width = r * (1 - row / 8)
            draw.line((x-width, h*(.74+row*.035), x+width, h*(.74+row*.035)), fill=sky, width=3)
        exif = Image.Exif()
        lat, lon = [(25, 12), (46, 7), (5, 34), (39, 24)][i // 6]
        exif[34853] = {1: 'N', 2: (lat, 0, 0), 3: 'E', 4: (lon, 0, 0)}
        photo.save(folder / f'Coast-{i+1:02}.jpg', exif=exif)


def sample_collection(folder):
    """Short independent test pulses for the real sample indexer."""
    folder.mkdir()
    for i in range(36):
        hz = 85 + 44 * (i % 12)
        count = 1000 + i * 157
        with wave.open(str(folder / f'Pulse-{i+1:02}.wav'), 'wb') as stream:
            stream.setparams((1, 2, 16000, 0, 'NONE', ''))
            stream.writeframes(b''.join(struct.pack('<h', int(17500 * (1 - j/count) ** (1 + i % 4)
                * math.sin(math.tau * hz * j / 16000))) for j in range(count)))


def screen_inputs(root, paths, keys):
    photos, sounds = root / 'Coast', root / 'Samples'
    photo_collection(photos)
    sample_collection(sounds)
    # Synthetic east-west path with a north-south ridge just east of the site.
    terrain = root / 'Radio'
    terrain.mkdir()
    row = b''.join(struct.pack('>h', round(120 + 500 * math.exp(-((x-652)/9)**2)))
                   for x in range(1201))
    (terrain / 'N20E000.hgt').write_bytes(row * 1201)
    folders = {'masonry': photos, 'similarity': photos, 'globe': photos,
               'constellation': sounds, 'rack': sounds}
    for view in ('list', 'columns', 'shelf', 'search', 'index', 'rename', 'trash', 'drive-jobs'):
        folders[view] = paths['folders']
    viewers = {**paths, 'compare': paths['gerber'], 'rf': paths['touchstone'], 'optical': photos}
    result = {}
    for key in keys:
        _, host, name = key.split('-', 2)
        if key == 'screen-tool-antenna-coverage':
            result[key] = terrain
        elif host == 'tool':
            result[key] = paths['audio'] if name == 'quick-palette' else root
        elif host == 'files':
            result[key] = folders[name]
        elif host == 'viewer':
            result[key] = viewers[name]
        else:
            raise ValueError(f'Unknown screen {key}')
    return result
