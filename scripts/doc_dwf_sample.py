"""Generate an original two-sheet DWF for the file strip guide."""
import struct
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo
import zlib

from ui_acceptance_fixtures import png_chunk


def rectangle(left, top, right, bottom):
    return [(left, top, right, top), (left, top, left, bottom),
            (right, top, right, bottom), (left, bottom, right, bottom)]


# Each sheet has structural lines, fixtures and accents. Use the same
# coordinates for both its W2D linework and its saved raster preview.
SHEETS = [
    ('A01 Studio plan', [
        [(32, 32, 288, 32), (32, 32, 32, 176), (32, 176, 108, 176),
         (146, 176, 288, 176), (288, 32, 288, 176), (172, 32, 172, 96),
         (172, 126, 172, 176), (172, 104, 210, 104), (240, 104, 288, 104)],
        [*rectangle(44, 50, 62, 114), *rectangle(88, 60, 138, 90), *rectangle(184, 44, 276, 82),
         (196, 160, 272, 160), (272, 122, 272, 160), (258, 122, 272, 122),
         (258, 122, 258, 146), (196, 146, 258, 146), (196, 146, 196, 160)],
        [(72, 32, 136, 32), (200, 32, 256, 32), (288, 52, 288, 80), (52, 176, 84, 176)],
    ]),
    ('A02 South elevation', [
        [(32, 168, 288, 168), (42, 52, 42, 168), (278, 52, 278, 168),
         *rectangle(34, 42, 286, 52)],
        [*rectangle(60, 86, 116, 136), *rectangle(204, 86, 260, 136),
         (136, 78, 136, 168), (136, 78, 184, 78), (184, 78, 184, 168)],
        [(88, 86, 88, 136), (232, 86, 232, 136), (172, 126, 176, 126)],
    ]),
]


def thumbnail(lines):
    width, height = 320, 208
    grid, background = bytes.fromhex('234963'), bytes.fromhex('15364f')
    rows = [bytearray(b'\0' + b''.join(grid if x % 16 == 0 or y % 16 == 0 else background
                                       for x in range(width))) for y in range(height)]
    for group, color, radius in zip(lines, ['f0f8ff', '62dccc', 'fac66a'], [2, 1, 2]):
        for x1, y1, x2, y2 in group:
            start = 1 + (x1 - radius) * 3
            pixels = bytes.fromhex(color) * (x2 - x1 + radius * 2 + 1)
            for y in range(y1 - radius, y2 + radius + 1):
                rows[y][start:start + len(pixels)] = pixels
    return (b'\x89PNG\r\n\x1a\n' +
            png_chunk(b'IHDR', struct.pack('>2I5B', width, height, 8, 2, 0, 0, 0)) +
            png_chunk(b'IDAT', zlib.compress(b''.join(rows), 9)) + png_chunk(b'IEND', b''))


def dwf_example(sample):
    path = sample('dwf', 'Layout.dwf')
    manifest = ['<dwf:Manifest xmlns:dwf="DWF-Manifest:6.0" version="6.0"><dwf:Sections>']
    files = {}
    for index, (title, lines) in enumerate(SHEETS, 1):
        name = f'com.autodesk.dwf.ePlot_{index}'
        image, stream, descriptor = (f'{name}\\{s}' for s in ['sheet.png', 'sheet.w2d', 'descriptor.xml'])
        files[image] = thumbnail(lines)
        strokes = [f'L {x1},{208-y1} {x2},{208-y2}' for layer in lines for x1, y1, x2, y2 in layer]
        files[stream] = '\n'.join(['(W2D V06.00)', *strokes, '(EndOfDWF)'])
        drawing = f'role="2d streaming graphics" mime="application/x-w2d" href="{stream}"'
        cover = f'role="thumbnail" mime="image/png" href="{image}"'
        files[descriptor] = (
            f'<ePlot:Page xmlns:ePlot="DWF-ePlot:1.2" version="1.2" name="{title}" plotOrder="{index}">'
            '<ePlot:Paper units="mm" width="320" height="208"/><ePlot:Resources>'
            f'<ePlot:GraphicResource {drawing}/><ePlot:ImageResource {cover}/>'
            '</ePlot:Resources></ePlot:Page>')
        manifest.append(
            f'<dwf:Section type="com.autodesk.dwf.ePlot" name="{name}" title="{title}"><dwf:Toc>'
            f'<dwf:Resource role="descriptor" mime="text/xml" href="{descriptor}"/>'
            f'<dwf:Resource {drawing}/><dwf:Resource {cover}/></dwf:Toc></dwf:Section>')
    manifest.append('</dwf:Sections></dwf:Manifest>')
    with path.open('wb') as output:
        output.write(b'(DWF V06.00)')
        with ZipFile(output, 'w') as archive:
            archive.writestr(ZipInfo('manifest.xml'), ''.join(manifest), ZIP_DEFLATED)
            for name, data in files.items():
                archive.writestr(ZipInfo(name), data, ZIP_DEFLATED)
    return path
