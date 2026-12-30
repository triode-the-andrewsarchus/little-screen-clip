"""Owned WordPerfect streams and XML iWork packages for the interactive guide."""
import struct
from zipfile import ZipFile, ZipInfo
import zlib

from ui_acceptance_fixtures import png_chunk


def chart(width, height, values, *, schedule=False):
    """An indexed PNG of the schedule or attendance figures in the sample."""
    pixels = [bytearray(width) for _ in range(height)]

    def box(x, y, w, h, color):
        for line in pixels[y:y + h]:
            line[x:x + w] = bytes([color]) * w

    box(0, 0, width, 18, 1)
    box(8, 7, 40, 4, 2)
    box(width - 17, 6, 9, 6, 3)
    if schedule:
        for i, duration in enumerate(values):
            y = 30 + i * 24
            box(9, y, 12, 15, 2 if i != 1 else 3)
            box(27, y + 1, duration, 5, 1)
            box(27, y + 10, 29, 3, 4)
    else:
        for y in range(30, 91, 15):
            box(10, y, width - 20, 1, 4)
        for i, total in enumerate(values):
            box(15 + i * 24, 90 - total, 15, total, 2 if i != 5 else 3)
    return (b'\x89PNG\r\n\x1a\n'
            + png_chunk(b'IHDR', struct.pack('>2I5B', width, height, 8, 3, 0, 0, 0))
            + png_chunk(b'PLTE', bytes.fromhex('fffaf1 123754 159c98 fd7243 c3d9dc'))
            + png_chunk(b'IDAT', zlib.compress(b''.join(b'\0' + row for row in pixels)))
            + png_chunk(b'IEND', b''))


def slide(number, title, values):
    return f'''<key:slide sfa:ID="slide{number}">
      <key:stylesheet sfa:ID="sheet{number}"><sf:styles>
        <sf:placeholder-style sfa:ID="style{number}"><sf:property-map>
          <sf:geometry><sf:geometry><sf:naturalSize sfa:w="800" sfa:h="120"/>
          <sf:size sfa:w="800" sfa:h="120"/><sf:position sfa:x="0" sfa:y="0"/>
          </sf:geometry></sf:geometry>
        </sf:property-map></sf:placeholder-style>
      </sf:styles></key:stylesheet>
      <key:title-placeholder sfa:ID="title{number}">
        <sf:style><sf:placeholder-style-ref sfa:IDREF="style{number}"/></sf:style>
        <key:text><sf:text-storage sf:kind="textbox"><sf:text-body>
          <sf:p>{title}</sf:p><sf:p>January to June  {', '.join(map(str, values))}</sf:p>
        </sf:text-body></sf:text-storage></key:text>
      </key:title-placeholder>
      <key:page><sf:layers><sf:layer sfa:ID="layer{number}"><sf:drawables>
        <sf:title-placeholder-ref sfa:IDREF="title{number}"/>
      </sf:drawables></sf:layer></sf:layers></key:page>
    </key:slide>'''


def office_examples(sample):
    # WPC 2.2 with a bold heading followed by regular body text.
    sample('wordperfect', 'Notes.wpd').write_bytes(
        b'\xffWPC\x10\0\0\0\x01\x2c\x02\x02\0\0\0\0'
        b'\xc3\0\1\xc3Harbor notes\xc3\0\x80\xc3. '
        b'The new ferry opens on Saturday. Meet at the east pier before the first crossing.\r')
    with ZipFile(sample('pages', 'Schedule.pages'), 'w') as pages:
        pages.writestr(ZipInfo('index.xml'), '''<?xml version="1.0"?>
        <sl:document xmlns:sl="http://developer.apple.com/namespaces/sl"
          xmlns:sf="http://developer.apple.com/namespaces/sf" sl:version="92008102400">
          <sf:text-storage sf:kind="body"><sf:text-body>
          <sf:p>Ferry opening day</sf:p>
          <sf:p>09:00  <sf:span>Welcome at the east pier</sf:span></sf:p>
          <sf:p>09:30  First crossing</sf:p>
          <sf:p>10:30  Island walk</sf:p>
          <sf:p>12:00  Return to the harbor</sf:p>
          </sf:text-body></sf:text-storage>
        </sl:document>''')
        pages.writestr(ZipInfo('QuickLook/Thumbnail.png'),
                       chart(100, 130, [30, 60, 40, 50], schedule=True))

    data = [('Ferry passengers', [16, 25, 23, 41, 56, 65]),
            ('Bicycles on board', [8, 12, 23, 36, 32, 46])]
    with ZipFile(sample('keynote', 'Pitch.key'), 'w') as keynote:
        slides = ''.join(slide(i, title, values) for i, (title, values) in enumerate(data))
        keynote.writestr(ZipInfo('index.apxl'), f'''<?xml version="1.0"?>
        <key:presentation xmlns:key="http://developer.apple.com/namespaces/keynote2"
         xmlns:sfa="http://developer.apple.com/namespaces/sfa"
         xmlns:sf="http://developer.apple.com/namespaces/sf" key:version="92008102400">
         <key:size sfa:w="800" sfa:h="500"/>
         <key:slide-list>{slides}</key:slide-list>
        </key:presentation>''')
        for i, (_, values) in enumerate(data):
            keynote.writestr(ZipInfo(f'thumbs/st{i}.png'), chart(160, 100, values))
