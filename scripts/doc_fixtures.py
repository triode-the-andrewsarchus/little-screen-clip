"""Small owned inputs for Files. No samples are taken from the user's desktop."""
import base64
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



def sprite_fixture():
    """An eight-frame RGBA cel and an animation tag."""
    def chunk(code, payload):
        return struct.pack('<IH', len(payload) + 6, code) + payload

    frames = []
    for i in range(8):
        chunks = []
        if i == 0:
            layer = struct.pack('<6HB3xH', 1, 0, 0, 0, 0, 0, 255, 4) + b'Buoy'
            tag = struct.pack('<H8xHHBH6x4xH', 1, 0, 7, 0, 0, 4) + b'Bob!'
            chunks = [chunk(0x2004, layer), chunk(0x2018, tag)]
        y0 = 14 + round(math.sin(i * math.pi / 4) * 4)
        pixels = bytearray()
        for y in range(32):
            for x in range(48):
                color = (16, 39, 67) if y < 21 else (43, 155, 176)
                if (x - 24)**2 + (y - y0)**2 < 41:
                    color = (255, 241, 190) if abs(y-y0) < 2 else (244, 97, 65)
                pixels.extend((*color, 255))
        cel = struct.pack('<HhhBHh5xHH', 0, 0, 0, 255, 2, 0, 48, 32)
        chunks.append(chunk(0x2005, cel + zlib.compress(pixels)))
        data = b''.join(chunks)
        frames.append(struct.pack('<IHHH2xI', 16 + len(data), 0xf1fa, len(chunks), 110, len(chunks)) + data)
    body = b''.join(frames)
    header = struct.pack('<I5HIH8xB3xHBB', 128 + len(body), 0xa5e0, 8, 48, 32, 32, 1, 110, 0, 256, 1, 1)
    return header.ljust(128, b'\0') + body


def reference_examples(sample, audio):
    from PIL import Image, PngImagePlugin
    from io import BytesIO

    sample('sprite', 'buoy.aseprite').write_bytes(sprite_fixture())
    sample('swatches', 'harbor.gpl').write_text(
        'GIMP Palette\nName: Harbor\nColumns: 4\n#\n16 39 67 Deep\n43 155 176 Tide\n'
        '244 97 65 Buoy\n255 241 190 Sand\n180 218 218 Mist\n75 101 148 Storm\n')
    sample('grading', 'warm.cube').write_text(
        'LUT_3D_SIZE 2\n0.09 0.02 0.03\n1 0.1 0.04\n0.1 0.86 0\n1 1 0.04\n'
        '0.18 0.14 0.75\n1 0 0.87\n0.11 1 0.9\n1 0.95 0.82\n')
    workflow = json.dumps(dict(nodes=[
        dict(id=i, type=t, pos=[i * 220, (i % 2)*68])
        for i, t in enumerate(['LoadImage', 'ImageScale', 'PreviewImage'])],
        links=[[1, 0, 0, 1, 0, 'IMAGE'], [2, 1, 0, 2, 0, 'IMAGE']]))
    sample('workflow', 'resize.json').write_text(workflow)
    meta = PngImagePlugin.PngInfo()
    meta.add_text('workflow', workflow, zip=True)
    image = Image.new('RGB', (72, 48), '#164462')
    image.paste('#54b2b8', (0, 29, 72, 48))
    image.paste('#ffd996', (43, 11, 55, 23))
    image.save(sample('workflow-png', 'resize.png'), pnginfo=meta)
    portrait = BytesIO()
    image.save(portrait, format='PNG')
    sample('contact', 'office.vcf').write_text(
        'BEGIN:VCARD\nVERSION:3.0\nFN:Harbor Office\nEMAIL:office@example.org\n'
        'TEL:+1 202 555 0148\nPHOTO;ENCODING=b;TYPE=PNG:' +
        base64.b64encode(portrait.getvalue()).decode() + '\nEND:VCARD\n')
    sample('shortcut', 'example.url').write_text('[InternetShortcut]\nURL=https://example.org/\n')
    sample('offline-html', 'notice.html').write_text(
        '<style>body{margin:8%;font:24px sans-serif;background:#123647;color:#e2faf4}'
        'h1{padding-bottom:12px;border-bottom:4px solid #ffb768;color:#ffcc94}</style>'
        '<h1>Marina notice</h1><p>The footbridge closes at dusk.</p><p>Use the east gate after hours.</p>')
    playlist = sample('playlist', 'harbor.m3u8')
    playlist.write_text('#EXTM3U\n#EXTINF:4,Frequency sweep\nsweep.wav\n')
    shutil.copyfile(audio, playlist.parent / 'sweep.wav')
    sample('notation', 'exercise.abc').write_text('X:1\nT:Scale exercise\nL:1/4\nK:C\nCDEF|GABc|cBAG|FEDC|\n')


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
    shutil.copyfile(ROOT / 'crates/little-clip-core/LICENSE-dadaspec', sample('license', 'LICENSE.md'))
    reading_room(sample)
    cartridge_examples(sample)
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
    reference_examples(sample, paths['audio'])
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
    # All system examples use the same empty file. The sandbox renders only
    # the synthetic observation named by the screen, never a host kernel path.
    viewers = {**paths, 'compare': paths['gerber'], 'rf': paths['touchstone'], 'optical': photos,
               'system-memory': paths['system'], 'system-sensors': paths['system']}
    viewers['embedded-base'] = paths['base'].with_name('Index.md')
    catalog = json.loads((ROOT / 'crates/clip-file-formats/src/license/catalog.json').read_text())
    template = next(entry['text'] for entry in catalog if entry['id'] == 'MIT')
    edited = paths['license'].with_name('COPYING.txt')
    edited.write_text(template.replace('[year] [fullname]', '2026 Example Observatory')
                      .replace('without restriction', 'for educational use only'))
    viewers['edited-license'] = edited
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
def night_sky():
    """An original observatory illustration for the sample card and labels."""
    from PIL import Image, ImageDraw
    picture = Image.new('RGB', (360, 500))
    pen = ImageDraw.Draw(picture)
    for y in range(500):
        pen.line((0, y, 360, y), fill=(17 + y // 6, 22 + y // 4, 61 + y // 4))
    for i in range(115):
        x, y = (17 + i * 109) % 360, (23 + i * i * 47) % 310
        r = 2 if i % 11 else 4
        pen.ellipse((x-r, y-r, x+r, y+r), fill='#fff2cd')
    pen.ellipse((74, 72, 282, 280), fill='#ffc990')
    pen.ellipse((115, 48, 301, 233), fill='#272d56')
    pen.polygon([(0, 368), (85, 251), (196, 337), (282, 263), (360, 330),
                 (360, 500), (0, 500)], fill='#2e466e')
    pen.polygon([(0, 420), (130, 322), (220, 380), (360, 301), (360, 500), (0, 500)], fill='#141e39')
    pen.pieslice((114, 205, 246, 337), 180, 360, fill='#77e2e2')
    pen.line((182, 246, 260, 168), width=19, fill='#162146')
    pen.rectangle((106, 268, 254, 395), fill='#182547')
    for x in range(122, 238, 23):
        pen.rectangle((x, 277, x+9, 298), fill='#ffbf70')
    pen.polygon([(0, 375), (220, 320), (360, 358), (360, 500), (0, 500)], fill='#0e152e')
    return picture


def reading_room(sample):
    from PIL.PngImagePlugin import PngInfo
    card = {
        'name': 'Iona', 'creator': 'Night Shift', 'character_version': '1.2',
        'description': 'The observatory keeper who maps drifting constellations.',
        'personality': 'Curious, patient and precise.',
        'scenario': 'A hilltop observatory just before a lunar eclipse.',
        'first_mes': 'I found a star beyond the edge of our chart. Want to see?',
        'alternate_greetings': ['Ready for the eclipse?', 'The sky is clear tonight.'],
        'tags': ['Astronomy', 'Adventure', 'Stargazing'],
        'mes_example': '{{user}}: Which star?\n{{char}}: The little amber one above the pines.',
        'character_book': {'name': 'Field notes', 'entries': [
            {'keys': ['Cairn'], 'content': 'The highest peak on the island.', 'enabled': True}]},
    }
    info = PngInfo()
    data = json.dumps({'spec': 'chara_card_v3', 'spec_version': '3.0', 'data': card})
    info.add_text('ccv3', base64.b64encode(data.encode()).decode('ascii'))
    art = night_sky()
    art.save(sample('character-card', 'Iona.png'), pnginfo=info)
    board = sample('canvas', 'Observatory.canvas')
    art.save(board.with_name('Lookout.png'))
    board.write_text(json.dumps({'nodes': [
        dict(id='a', type='group', label='Night shift', x=-72, y=-66, width=920, height=452, color='6'),
        dict(id='b', type='text', text='Survey plan\n\nCheck the western ridge before the moon rises.',
             x=-20, y=90, width=224, height=155, color='3'),
        dict(id='c', type='file', file='Lookout.png', x=336, y=-16, width=168, height=230, color='5'),
        dict(id='d', type='link', url='https://jsoncanvas.org/', x=317, y=272, width=213, height=64, color='4'),
        dict(id='e', type='text', text='Field notes\n\nRecord the sky brightness and wind at midnight.',
             x=620, y=86, width=188, height=160, color='#ee8461'),
    ], 'edges': [
        dict(id='ab', fromNode='b', toNode='c', fromSide='right', toSide='left', label='Location'),
        dict(id='ac', fromNode='c', toNode='e', fromSide='right', toSide='left', label='Report'),
        dict(id='ad', fromNode='c', toNode='d', fromSide='bottom', toSide='top', color='4'),
    ]}, indent=2))
    base = sample('base', 'Reading.base')
    definition = '''filters:
  and:
    - 'file.hasTag("book")'
    - 'file.ext == "md"'
formulas:
  progress: 'if(status == "Read", "Finished", "In progress")'
  score: '(rating * 20).toFixed(0) + "%"'
summaries:
  Mean: 'values.mean().round(2)'
properties:
  file.name:
    displayName: Book
  formula.progress:
    displayName: Progress
  formula.score:
    displayName: Score
views:
  - type: table
    name: Reading list
    order: [file.name, author, formula.progress, rating, formula.score]
    sort:
      - property: rating
        direction: DESC
    summaries:
      rating: Mean
  - type: cards
    name: Shelf
    order: [file.name, author, status, rating]
'''
    base.write_text(definition)
    for name, author, status, rating in [('Star Atlas', 'N. Reyes', 'Reading', 4),
                                         ('Blue Hours', 'E. Lin', 'Read', 5),
                                         ('Field Notes', 'F. Lane', 'Read', 3),
                                         ('Eclipse', 'J. Le', 'Reading', 5)]:
        base.with_name(name + '.md').write_text(
            f'---\ntags: [book]\nauthor: {author}\nstatus: {status}\nrating: {rating}\n---\n# {name}\n')
    base.with_name('Index.md').write_text(
        '# Observatory library\n\n![[Reading.base#Shelf]]\n\n## All books\n\n' +
        '```base\n' + definition + '```\n')


def ds_example(art):
    """Store the label as a DS menu banner with a tiled 4-bit icon."""
    cart = bytearray(131072)
    cart[:18] = b'NIGHT SHIFT ASHE01'
    offset = 0x2000
    struct.pack_into('<I', cart, 0x68, offset)
    banner = memoryview(cart)[offset:]
    banner[0] = 1
    icon = art.resize((32, 32)).quantize(colors=15)
    palette = icon.getpalette()
    for index in range(15):
        r, g, b = palette[index * 3:index * 3 + 3]
        color = (r >> 3) | (g >> 3) << 5 | (b >> 3) << 10
        struct.pack_into('<H', banner, 0x222 + 2 * index, color)
    for y in range(32):
        for x in range(0, 32, 2):
            tile = y // 8 * 4 + x // 8
            pos = 0x20 + tile * 32 + y % 8 * 4 + x % 8 // 2
            banner[pos] = (icon.getpixel((x, y)) + 1) | (icon.getpixel((x + 1, y)) + 1) << 4
    title = 'Night Shift'.encode('utf-16le')
    banner[0x340:0x340 + len(title)] = title
    crc = 0xffff
    for byte in cart[:0x15e]:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ (0xa001 if crc & 1 else 0)
    struct.pack_into('<H', cart, 0x15e, crc)
    return cart


def cartridge_examples(sample):
    """Small synthetic headers and empty storage. No game code or console graphics."""
    art = night_sky().crop((0, 0, 360, 360))
    def put(ext, data, label=False):
        path = sample('cart-' + ext, 'Night Shift.' + ext)
        path.write_bytes(data)
        if label:
            art.save(path.with_suffix('.png'))

    put('nes', b'NES\x1a' + bytes([1, 1, 3, 0]) + bytes(8 + 16384 + 8192), True)
    cart = bytearray(65536)
    cart[:4] = bytes.fromhex('80 37 12 40')
    cart[32:43] = b'NIGHT SHIFT'
    cart[59:63] = b'NSHE'
    put('z64', cart, True)
    put('nds', ds_example(art))
    cart = bytearray(32768)
    cart[0xa0:0xb2] = b'NIGHT SHIFT ASHE01'
    cart[0xb2] = 0x96
    cart[0xbd] = (-sum(cart[0xa0:0xbd]) - 25) & 255
    put('gba', cart, True)
    for ext, flag in [('gb', 0), ('gbc', 0xc0)]:
        cart = bytearray(32768)
        cart[0x134:0x13f] = b'NIGHT SHIFT'
        cart[0x143], cart[0x147], cart[0x149], cart[0x14a] = flag, 0x13, 3, 1
        cart[0x14d] = (-sum(cart[0x134:0x14d])-25) & 255
        put(ext, cart, flag != 0)
    cart = bytearray(65536)
    cart[0xffc0:0xffcb] = b'NIGHT SHIFT'
    cart[0xffd5], cart[0xffd7] = 0x31, 6
    cart[0xffdc:0xffe0] = bytes.fromhex('55 55 aa aa')
    put('sfc', cart, True)
    cart = bytearray(32768)
    cart[0x100:0x104] = b'SEGA'
    cart[0x150:0x15b] = b'NIGHT SHIFT'
    put('gen', cart, True)
    cart = bytearray(8192)
    cart[0x1ff0:0x1ff8] = b'TMR SEGA'
    for ext, flag in [('gg', 0x6a), ('sms', 0x3a)]:
        cart[0x1fff] = flag
        put(ext, cart)
