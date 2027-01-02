"""Small owned inputs for Files. No samples are taken from the user's desktop."""
import base64
import gzip
import json
import lzma
import math
from pathlib import Path
import shutil
import struct
import wave
from zipfile import ZipFile
import zlib

from doc_disk_samples import disk_examples
from doc_boot_samples import boot_examples, cpio
from doc_profile_samples import profile_examples
from doc_raster_samples import raster_examples
from doc_engineering_samples import engineering_examples
from doc_firmware_samples import firmware_examples, binary_example
from doc_hardware_samples import hardware_examples
from doc_storage_samples import storage_examples
from doc_appliance_samples import appliance_examples
from doc_virtual_disks import virtual_disk_examples
from doc_windows_packages import windows_examples
from doc_dwf_sample import dwf_example
from doc_office_samples import office_examples
from doc_pads_sample import pads_example
import ui_acceptance_fixtures as fixtures


ROOT = Path(__file__).resolve().parents[1]
CORE = ROOT / 'crates/little-clip-core/tests/fixtures'
FILES = ROOT / 'crates/clip-file-manager/tests/fixtures'
FORMATS = ROOT / 'crates/clip-file-formats/tests/fixtures'
SCENES = ROOT / 'crates/little-clip-scene/tests/fixtures'
DIAGRAMS = ROOT / 'docs/examples/diagrams'

SAMPLES = {
    'openscad': CORE / 'models/flange.scad',
    'ifc': CORE / 'models/tower.ifc',
    'usd': CORE / 'models/lantern.usda',
    'usdz': CORE / 'models/lantern.usdz',
    'collada': CORE / 'models/beacon.dae',
    'studio-mesh': CORE / 'models/beacon.3ds',
    'vrml': CORE / 'models/beacon.wrl',
    'x3d': CORE / 'models/beacon.x3d',
    'e57': CORE / 'models/atrium.e57',
    'colmap': CORE / 'models/colmap/points3D.txt',
    'timeline': FORMATS / 'workshop.aup',
    'resin': FORMATS / 'reef.ctb',
    'photon': FORMATS / 'reef.photon',
    'pwma': FORMATS / 'reef.pwma',
    'print-package': CORE / 'models/flange.3mf',
    'maxpatch': FORMATS / 'harbor.maxpat',
    'illustrator': FORMATS / 'harbor.ai',
    'coreldraw': FORMATS / 'harbor.cdr',
    'bpg': FORMATS / 'coast.bpg',
    'jxr': FORMATS / 'peaks.jxr',
    'wdp': FORMATS / 'aurora.wdp',
    'eps': FORMATS / 'harbor.eps',
    'emf': FORMATS / 'harbor.emf',
    'wmf': FORMATS / 'harbor.wmf',
    'cgm': FORMATS / 'harbor.cgm',
    'affinity': FORMATS / 'harbor.afdesign',
    'pixelmator-pro': FORMATS / 'harbor.pxd',
    'pixelmator': FORMATS / 'harbor.pxm',
    'film': FORMATS / 'bars.dpx',
    'dreams': FORMATS / 'embedded-preview.drm',
    'heics': FORMATS / 'harbor.heics',
    'heifs': FORMATS / 'harbor.heifs',
    'illustration': FORMATS / 'harbor.clip',
    'sketch': FORMATS / 'harbor.sketch',
    'indesign': FORMATS / 'harbor.idml',
    'hdf': FORMATS / 'tide.h5',
    'visio': CORE / 'office/process.vsdx',
    'sidecar': FORMATS / 'harbor.xmp',
    'lightburn': FORMATS / 'tile.lbrn2',
    'numpy': FORMATS / 'surface.npz',
    'sensor-recording': FORMATS / 'rover.mcap',
    'volume': FORMATS / 'phantom.nii.gz',
    'dicom': FORMATS / 'phantom.dcm',
    'geo-raster': FORMATS / 'ridge.tif',
    'netcdf': FORMATS / 'tide.nc',
    'matlab': FORMATS / 'tide.mat',
    'zarr': FORMATS / 'tide.zarr',
    'weather': FORMATS / 'breeze.grib2',
    'valvemap': FORMATS / 'valve/atrium.bsp',
    'hammer': FORMATS / 'valve/atrium.vmf',
    'valvematerials': FORMATS / 'harbor.vmt',
    'valvepackages': FORMATS / 'harbor_dir.vpk',
    'voxel': FORMATS / 'voxel/arch.litematic',
    'nbt': FORMATS / 'voxel/arch.nbt',
    'mc-region': FORMATS / 'voxel/r.0.0.mcr',
    'bedrock': FORMATS / 'voxel/arch.mcworld',
    'bedrockpacks': FORMATS / 'voxel/arch.mcpack',
    'scratch': FORMATS / 'harbor.sb3',
    'blockly': FORMATS / 'harbor.blocks',
    'node-red': FORMATS / 'harbor-node-red.json',
    'n8n': FORMATS / 'harbor-n8n.json',
    'android': FORMATS / 'harbor.apk',
    'java-archive': FORMATS / 'harbor.jar',
    'chrome-extension': FORMATS / 'harbor.crx',
    'firefox-extension': FORMATS / 'harbor.xpi',
    'iso': FORMATS / 'harbor.iso',
    'squashfs': FORMATS / 'harbor.squashfs',
    'motion': CORE / 'models/walk.bvh',
    'lidar': CORE / 'models/survey.las',
    'robot': CORE / 'models/arm.urdf',
    'gis': CORE / 'geography/harbor.osm',
    'levels': FORMATS / 'harbor.wad',
    'textures': FORMATS / 'survey.ktx',
    'wavetable': FORMATS / 'tide.wt',
    'animation': FORMATS / 'beacon.lottie',
    'paper': FORMATS / 'harbor.xps',
    'scans': FORMATS / 'shore.djvu',
    'software': FORMATS / 'harbor.deb',
    'subtitles': CORE / 'subtitles/sample.vtt',
    'video': CORE / 'video/playback-colors.mp4',
    'mpeg-video': CORE / 'video/synthetic.m2v',
    'tracker': CORE / 'audio/synthetic.xm',
    'instruments': CORE / 'multisample/harbor.sf2',
    'codecs': CORE / 'panels.jxl',
    'layers': CORE / 'layered.kra',
    'raw': CORE / 'raw/oriented-preview.dng',
    'fonts': FILES / 'fonts/latin.woff',
    'embroidery': CORE / 'embroidery/Wildflower.dst',
    'handwriting': CORE / 'notebooks/xournal/load/pages.xopp',
    'notebook': FILES / 'notebooks/sample.ipynb',
    'books': CORE / 'ebooks/journey.epub',
    'comics': FILES / 'comic.cbt',
    'columnar': FORMATS / 'channels.parquet',
    'outlook': FORMATS / 'harbor.msg',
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


def activity_recording():
    """Encode a small FIT activity with signed semicircle coordinates and sensors."""
    def definition(local, message, fields):
        return struct.pack('<BBBH B', 0x40 | local, 0, 0, message, len(fields)) + bytes(
            byte for field in fields for byte in field)

    def checksum(data):
        crc = 0
        for byte in data:
            crc ^= byte
            for _ in range(8):
                crc = (crc >> 1) ^ (0xA001 if crc & 1 else 0)
        return struct.pack('<H', crc)

    body = definition(1, 0, [(0, 1, 0)]) + bytes([1, 4])
    body += definition(0, 20, [(253, 4, 0x86), (0, 4, 0x85), (1, 4, 0x85),
                               (2, 2, 0x84), (3, 1, 2), (5, 4, 0x86)])
    for index in range(12):
        latitude = round((44.02 + index * .0004) * (2**31 / 180))
        longitude = round((-68.21 + index * .0003) * (2**31 / 180))
        body += struct.pack('<BIiiHBI', 0, 1110000000 + index * 8, latitude, longitude,
                            2640 + index * 5, 85 + index * 2, index * 5200)
    header = struct.pack('<BBHI4s', 14, 0x10, 2100, len(body), b'.FIT')
    data = header + checksum(header) + body
    return data + checksum(data)


def easyeda_example(sample):
    """Two synthetic PCBs in one EasyEDA Pro archive, in mils."""
    boards = {'1' * 32: 'Controller', '2' * 32: 'Sensor'}
    with ZipFile(sample('easyeda-pro', 'Instruments.epro'), 'w') as archive:
        archive.writestr('project.json', json.dumps({'pcbs': boards, 'boards': {},
                                                    'devices': {}, 'footprints': {}}))
        for ident, width in zip(boards, (1200, 750)):
            rows = [
                ['DOCTYPE', 'PCB', '1.6'],
                ['CANVAS', 0, 0, 'mil', 1, 1, 1, 1, .1, .1, 1],
                ['LAYER', 1, 'TOP', 'Top Layer', 3, '#ff0000', 1, '#ff0000', 1],
                ['LAYER', 2, 'BOTTOM', 'Bottom Layer', 3, '#0000ff', 1, '#0000ff', 1],
                ['LAYER', 11, 'OUTLINE', 'Board Outline', 3, '#ff00ff', 1, '#ff00ff', 1],
                ['POLY', 'e1', 0, '', 11, 8, [0, 0, 'L', width, 0, width, 700, 0, 700, 0, 0], 0],
            ]
            for i in range(5 if width == 1200 else 3):
                x, y, net = 280 + 100 * i, 120 + i * 105, f'L{i}'
                rows.extend([
                    ['NET', net],
                    ['LINE', f'a{i}', 0, net, 1, 100, y, x, y, 16, 0],
                    ['VIA', f'b{i}', 0, net, '', x, y, 18, 42, 0, -1000, -1000, 0],
                    ['LINE', f'c{i}', 0, net, 2, x, y, x + 75, y + 75, 16, 0],
                    ['LINE', f'd{i}', 0, net, 2, x + 75, y + 75, width - 80, y + 75, 16, 0],
                ])
            archive.writestr(f'PCB/{ident}.epcb', '\n'.join(map(json.dumps, rows)))


def scientific_examples(sample):
    # A scalar vortex beam with a dark core and a full turn of phase.
    header = json.dumps({
        'width': 128, 'height': 128, 'pitch_mm': .012, 'wavelength_nm': 532.,
        'samples': 'Scalar64', 'origin': 'Generated', 'plane': 'Vortex beam',
        'convention': 'x right, y down, S/P, exp(-i omega t), V=2 Im(P conj(S))',
    }).encode()
    field = bytearray(struct.pack('<8sI', b'LSCOPT01', len(header)) + header)
    for y in range(-64, 64):
        for x in range(-64, 64):
            amplitude = math.exp(-(x*x + y*y) / 900) / 12
            field.extend(struct.pack('<dd', x * amplitude, y * amplitude))
    sample('optical', 'Vortex.lscfield').write_bytes(field)
    cards = [('SIMPLE', 'T'), ('BITPIX', '8'), ('NAXIS', '2'), ('NAXIS1', '64'),
             ('NAXIS2', '48'), ('OBJECT', "'Synthetic sky'"), ('EXPTIME', '3.0')]
    header = (''.join(f'{name:<8}= {value:>20}{"":50}' for name, value in cards)
              + 'END').encode().ljust(2880, b' ')
    pixels = bytes(min(255, round(20 + 230 * math.exp(-((x-38)**2+(y-28)**2)/75)
                                 + 115 * math.exp(-((x-15)**2+(y-12)**2)/12)))
                   for y in range(48) for x in range(64))
    sample('astronomy', 'survey.fits').write_bytes(header + pixels.ljust(5760, b'\0'))
    header = json.dumps({'__metadata__': {'name': 'Synthetic sensor weights'},
                         'sensor.weights': {'dtype': 'F32', 'shape': [2, 3], 'data_offsets': [0, 24]},
                         'sensor.bias': {'dtype': 'F32', 'shape': [2], 'data_offsets': [24, 32]}}).encode()
    header += b' ' * (-len(header) % 8)
    sample('tensor-models', 'sensor.safetensors').write_bytes(
        struct.pack('<Q', len(header)) + header + struct.pack('<8f', 1, 2, 3, 0, .5, 1, 0, .25))


def inspection_examples(sample):
    sample('can-database', 'console.dbc').write_text('VERSION "Synthetic console"\n\n'
        'NS_ :\n\nBS_:\n\nBU_: Console\n\nBO_ 291 ConsoleReading: 8 Console\n'
        ' SG_ Temperature : 0|12@1+ (0.1,-40) [-40|180] "C" Console\n'
        ' SG_ Signal : 16|8@1+ (1,0) [0|255] "dB" Console\n')
    sample('http-archive', 'requests.har').write_text(json.dumps({'log': {'version': '1.2', 'entries': [
        {'startedDateTime': f'2026-04-02T09:00:00.{start:03d}Z', 'time': duration,
         'request': {'method': 'GET', 'url': f'https://example.org/{name}'},
         'response': {'status': status, 'bodySize': size},
         'timings': {'dns': 5, 'connect': 12, 'wait': duration - 30, 'receive': 13}}
        for start, duration, name, status, size in [(0, 115, 'index.html', 200, 2200),
            (85, 45, 'layout.css', 200, 790), (140, 190, 'overview.png', 200, 16240),
            (152, 70, 'archive.js', 404, 120)] ]}}))
    sample('chess', 'opening.pgn').write_text('[Event "Fixture review"]\n[White "Avery"]\n'
        '[Black "Robin"]\n[Result "*"]\n\n1. d4 d5 2. Nf3 Nf6 3. Bf4 e6 4. e3 c5 *\n')
    sample('genealogy', 'family.ged').write_text('0 HEAD\n1 SOUR FIXTURE\n1 GEDC\n2 VERS 5.5.1\n'
        '0 @I1@ INDI\n1 NAME Avery /Vale/\n1 FAMS @F1@\n0 @I2@ INDI\n1 NAME Robin /Vale/\n'
        '1 FAMS @F1@\n0 @I3@ INDI\n1 NAME Jules /Vale/\n1 FAMC @F1@\n0 @F1@ FAM\n'
        '1 HUSB @I1@\n1 WIFE @I2@\n1 CHIL @I3@\n0 TRLR\n')
    sample('mailbox', 'dispatch.mbox').write_text('From office@example.org Tue Jan 06 09:00:00 2026\n'
        'From: Harbor Desk <office@example.org>\nSubject: Pier inspection\n\nMeet at the east gate.\n\n'
        'From surveys@example.org Tue Jan 06 09:15:00 2026\n'
        'From: Surveys <surveys@example.org>\nSubject: Tide measurements\n\nThe first reading is ready.\n')
    sample('web-archive', 'notice.mhtml').write_bytes(b'Subject: Notice archive\r\n'
        b'Content-Type: text/html; charset=utf-8\r\n\r\n<h1>Harbor archive</h1><p>Pier 4 opens at dawn.</p>')
    with ZipFile(sample('cad-package', 'bracket.FCStd'), 'w') as archive:
        archive.writestr('Document.xml', '<Document><Objects><Object name="Bracket" type="PartDesign::Body"/>'
            '<Object name="Pad" type="PartDesign::Pad"/></Objects><ObjectData><Object name="Bracket">'
            '<Properties><Property name="Label"><String value="Mounting bracket"/></Property>'
            '<Property name="Group"><LinkList><Link value="Pad"/></LinkList></Property></Properties>'
            '</Object><Object name="Pad"><Properties><Property name="Length"><Float value="24"/>'
            '</Property></Properties></Object></ObjectData></Document>')
    with ZipFile(sample('score-package', 'exercise.mscz'), 'w') as archive:
        archive.writestr('exercise.mscx', '<museScore version="4.0"><programVersion>4.0</programVersion><Score>'
            '<metaTag name="workTitle">Rhythm exercise</metaTag><Part><trackName>Clap</trackName></Part>'
            '<Staff><Measure><voice><Chord><durationType>quarter</durationType><Note><pitch>60</pitch></Note>'
            '</Chord></voice></Measure></Staff></Score></museScore>')
    with ZipFile(sample('music-project', 'field-recordings.dawproject'), 'w') as archive:
        archive.writestr('metadata.xml', '<MetaData><Title>Field recordings</Title><Artist>Harbor Desk</Artist></MetaData>')
        archive.writestr('project.xml', '''<Project version="1.0"><Application name="Fixture"/>
<Transport><Tempo value="108"/><TimeSignature numerator="4" denominator="4"/></Transport>
<Structure><Track id="a" name="Pier" color="#178777" contentType="audio"/>
<Track id="b" name="Wind" color="#7B62A3" contentType="audio"/></Structure>
<Arrangement><Lanes timeUnit="beats"><Lanes track="a"><Clips>
<Clip name="First reading" time="0" duration="9"/><Clip name="Second reading" time="13" duration="5"/>
</Clips></Lanes><Lanes track="b"><Clips><Clip name="Wind log" time="4" duration="16"/>
</Clips><Points><Target parameter="gain"/><RealPoint time="4" value="0.2"/>
<RealPoint time="9" value="0.8"/></Points></Lanes></Lanes></Arrangement></Project>''')
    scientific_examples(sample)


def new_media_examples(sample, audio):
    captions = sample('ttml', 'gate.ttml')
    captions.write_text('''<tt xmlns="http://www.w3.org/ns/ttml"><body><div>
<p begin="0.2s" end="1.8s">The east gate is open.</p>
<p begin="1.3s" end="3.2s">Watch for the incoming tide.</p>
<p begin="3.8s" end="5.0s">Use the handrail.</p>
</div></body></tt>''')
    cue = sample('cue-sheet', 'frequency-sweep.cue')
    cue.write_text('TITLE "Frequency sweep"\nFILE "sweep.wav" WAVE\n  TRACK 01 AUDIO\n'
                   '    TITLE "Low range"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n'
                   '    TITLE "High range"\n    INDEX 01 00:02:00\n')
    shutil.copyfile(audio, cue.with_name('sweep.wav'))
    sample('fitness', 'lookout.fit').write_bytes(activity_recording())
    shutil.copyfile(FILES / 'comic.cb7', sample('packed-archives', 'field-notes.7z'))
    sample('cpio', 'harbor.cpio').write_bytes(cpio([
        ('voyage.txt', b'Leave the harbor at first light.'),
        ('log/tide.csv', b'time,height\n06:00,1.2\n09:00,2.4\n'),
    ]))
    sample('compressed-stream', 'notices.txt.xz').write_bytes(lzma.compress(TEXT['text'][1].encode()))


def model_examples(paths, sample):
    for companion in ('cameras.txt', 'images.txt'):
        shutil.copyfile(SAMPLES['colmap'].with_name(companion), paths['colmap'].with_name(companion))
    with ZipFile(CORE / 'models/box-cad.zip') as models:
        sample('step', 'box.step').write_bytes(models.read('box.step'))
    sample('cad-drawing', 'marker.dxf').write_text('0\nSECTION\n2\nENTITIES\n0\nLWPOLYLINE\n8\nOutline\n'
        '70\n1\n10\n0\n20\n0\n42\n0.32\n10\n24\n20\n0\n10\n24\n20\n18\n10\n0\n20\n18\n'
        '0\nCIRCLE\n8\nDrill\n10\n12\n20\n9\n40\n3\n0\nENDSEC\n0\nEOF\n')


def asset_examples(sample):
    from PIL import ImageCms

    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile('sRGB'))
    sample('color-profile', 'display.icc').write_bytes(profile.tobytes())
    patterns = {'A': '708888F8888888', 'B': 'F08888F08888F0', 'C': '78808080808078',
                'D': 'F08888888888F0', 'E': 'F88080F08080F8', 'F': 'F88080F0808080'}
    glyphs = [f'STARTCHAR {ch}\nENCODING {ord(ch)}\nDWIDTH 6 0\nBBX 5 7 0 0\nBITMAP\n'
              + '\n'.join(bits[i:i+2] for i in range(0, len(bits), 2)) + '\nENDCHAR\n'
              for ch, bits in patterns.items()]
    sample('bitmap-font', 'pier.bdf').write_text('STARTFONT 2.1\nFONT Pier\nSIZE 7 75 75\n'
        'FONTBOUNDINGBOX 5 7 0 0\nCHARS 6\n' + ''.join(glyphs) + 'ENDFONT\n')
    widths = [620, 610, 680, 685, 550, 512, 700, 692, 280, 390, 650, 498, 862,
              690, 740, 575, 740, 622, 532, 568, 670, 620, 895, 634, 612, 585]
    advances = ''.join(f'C {code} ; WX {w} ; N {chr(code)} ;\n'
                       for code, w in enumerate(widths, 65))
    sample('font-metrics', 'pier.afm').write_text(
        'StartFontMetrics 4.1\nFontName Pier\nFamilyName Pier\nStartCharMetrics 26\n'
        + advances + 'EndCharMetrics\nStartKernData\nStartKernPairs 2\n'
        'KPX A V -72\nKPX T O -38\nEndKernPairs\nEndKernData\nEndFontMetrics\n')
    sample('presets', 'oscillator.vcvm').write_text(json.dumps({
        'plugin': 'Fundamental', 'model': 'VCO', 'version': '2.0',
        'params': [{'id': i, 'value': n} for i, n in enumerate([0.75, 12, 0.02, 0.5])]}))
    sample('patches', 'routing.pd').write_text(
        '#N canvas 20 20 640 480 12;\n#X obj 40 50 inlet~;\n#X obj 225 50 inlet~;\n'
        '#X obj 130 140 +~;\n#X obj 130 215 outlet~;\n'
        '#X connect 0 0 2 0;\n#X connect 1 0 2 1;\n#X connect 2 0 3 0;\n')
    sample('godot', 'landing.tscn').write_text(
        '[gd_scene format=3]\n[node name="Landing" type="Node2D"]\n'
        '[node name="Jetty" type="Node2D" parent="."]\nposition = Vector2(200, 120)\n'
        '[node name="Lamp" type="PointLight2D" parent="Jetty"]\nposition = Vector2(240, -90)\n')
    sample('bibliography', 'crossings.bib').write_text(
        '@book{atlas, author={Bell, Ana}, title={Atlas of Crossings}, year={2026}, publisher={Shore Press}}\n'
        '@article{shore, author={Lake, Ivo and Bell, Ana}, title={Shifting Sand}, journal={Coastal Notes}, year={2025}}\n')
    with ZipFile(sample('mindmap', 'route.xmind'), 'w') as archive:
        def topic(title, *nodes):
            return dict(id=title.lower(), title=title, children=dict(attached=nodes))
        sheets = [dict(title='Route', rootTopic=topic('Harbor', topic('Cove', topic('Signal'), topic('Landing')),
                                                      topic('Island', topic('Jetty'), topic('Lookout')))),
                  dict(title='Packing', rootTopic=topic('Kit', topic('Compass'), topic('Charts')))]
        archive.writestr('content.json', json.dumps(sheets))
        archive.writestr('metadata.json', '{}')
        archive.writestr('manifest.json', '{}')


def stream_examples(sample):
    sample('hls', 'Morning.m3u8').write_text("""#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:6
#EXT-X-MEDIA-SEQUENCE:117
#EXT-X-MAP:URI="init.mp4"
#EXTINF:5.75,
pier.m4s
#EXTINF:4.25,
bay.m4s
#EXT-X-DISCONTINUITY
#EXTINF:3.2,
hills.m4s
#EXTINF:2.0,
trail.m4s
#EXT-X-ENDLIST
""")
    sample('dash', 'Harbor.mpd').write_text("""<MPD xmlns="urn:mpeg:dash:schema:mpd:2011"
        type="static" mediaPresentationDuration="PT2M" minBufferTime="PT2S">
      <Period id="main">
        <AdaptationSet mimeType="video/mp4" codecs="avc1.4D401F">
          <SegmentTemplate timescale="1000" media="$RepresentationID$/part-$Number$.m4s"
                           initialization="$RepresentationID$/init.mp4">
            <SegmentTimeline><S t="0" d="5000" r="23"/></SegmentTimeline>
          </SegmentTemplate>
          <Representation id="high" bandwidth="5800000" width="1920" height="1080"/>
          <Representation id="mid" bandwidth="3400000" width="1280" height="720"/>
          <Representation id="low" bandwidth="1100000" width="854" height="480"/>
        </AdaptationSet>
      </Period>
    </MPD>""")

    # A structural fragment with four inert samples and explicit durations.
    def box(tag, body):
        return struct.pack('>I4s', 8 + len(body), tag) + body

    def fragment(offset):
        header = box(b'mfhd', struct.pack('>II', 0, 117))
        track = box(b'tfhd', struct.pack('>III', 0x20008, 1, 1024))
        time = box(b'tfdt', struct.pack('>II', 0, 16384))
        run = box(b'trun', struct.pack('>7I', 0x201, 4, offset, 12, 8, 8, 12))
        return box(b'moof', header + box(b'traf', track + time + run))

    data = box(b'styp', b'msdh' + bytes(4) + b'msdhmsix')
    sample('fragment', 'Pier.m4s').write_bytes(
        data + fragment(len(fragment(0)) + 8) + box(b'mdat', bytes(40)))


def web_font_example(path):
    """Add inert sample blocks to the guide's private copy of the WOFF fixture."""
    data = bytearray(path.read_bytes())
    xml = b'<metadata version="1.0">\n  <vendor name="Little Clip demo"/>\n</metadata>'
    compressed = zlib.compress(xml)
    private = b'Pier'
    data.extend(bytes(-len(data) % 4))
    metadata_offset = len(data)
    data.extend(compressed)
    data.extend(bytes(-len(data) % 4))
    struct.pack_into('>5I', data, 24, metadata_offset, len(compressed), len(xml),
                     len(data), len(private))
    data.extend(private)
    struct.pack_into('>I', data, 8, len(data))
    path.write_bytes(data)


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
    # Xournal keeps the last page's bitmap in an attached sibling file.
    background = SAMPLES['handwriting'].with_suffix('.xopp.bg_1.png')
    shutil.copyfile(background, paths['handwriting'].with_name(background.name))
    web_font_example(paths['fonts'])
    paths['raw'].with_suffix('.xmp').write_text(
        '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
        '<rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" '
        'xmp:Rating="4" xmp:Label="Harbor"/>'
        '</rdf:RDF></x:xmpmeta>')
    shutil.copyfile(ROOT / 'crates/little-clip-core/LICENSE-dadaspec', sample('license', 'LICENSE.md'))
    shutil.copyfile(FORMATS / 'harbor.vtf', paths['valvematerials'].with_suffix('.vtf'))
    model_examples(paths, sample)
    asset_examples(sample)
    disk_examples(sample)
    storage_examples(sample)
    appliance_examples(sample)
    virtual_disk_examples(sample)
    windows_examples(sample)
    dwf_example(sample)
    pads_example(sample)
    easyeda_example(sample)
    office_examples(sample)
    stream_examples(sample)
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
    new_media_examples(sample, paths['audio'])
    inspection_examples(sample)
    sample('rack', 'filter.vcv').write_text(rack())
    boot_examples(sample)
    profile_examples(sample)
    raster_examples(sample)
    firmware_examples(sample)
    engineering_examples(sample)
    hardware_examples(sample)
    binary_example(sample)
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
    # Pair the XMP example with its own copy of a generated original.
    shutil.copyfile(photos / 'Coast-05.jpg', paths['sidecar'].with_suffix('.jpg'))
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
    viewers = {**paths, 'compare': paths['gerber'], 'rf': paths['touchstone'],
               'system-memory': paths['system'], 'system-sensors': paths['system']}
    viewers['profile-compare'] = paths['pprof']
    viewers['kernel-compare'] = paths['vmlinux']
    viewers['initramfs-compare'] = paths['initrd']
    viewers['firmware-compare'] = paths['hex']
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
