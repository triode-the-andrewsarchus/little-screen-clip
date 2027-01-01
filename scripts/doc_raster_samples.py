"""Small local samples for legacy images, instruments and desktop configuration."""
from io import BytesIO
from math import sin
from struct import pack, pack_into


def _sgi(offset):
    width, height = 128, 80
    data = bytearray(512)
    pack_into('>HBBHHHHII', data, 0, 474, 0, 1, 3, width, height, 3, 0, 255)
    for channel in range(3):
        for y in range(height):
            for x in range(width):
                crest = 22 + 7*sin(x/13 + offset)
                if y < crest:
                    color = (22, 72+y*3, 120+y*3)
                elif (x - 40 - offset*12)**2 + (y - 47)**2 < 15**2:
                    color = (255, 229, 150)
                else:
                    color = (255-y*2, 145, 142+y)
                data.append(color[channel])
    return data


def _pads():
    data = bytearray(0x2a04)
    pack_into('<H', data, 0, len(data))
    data[4:20] = b'MPC1000 PGM 1.00'
    data[0x29d8] = 7
    for pad in range(64):
        start = 24 + pad*164
        data[0x2918 + pad] = 36 + pad
        data[0x2958 + 36 + pad] = pad
        data[start + 0x8f] = 88
        data[start + 0x90] = 50
        if pad % 16 < (12, 7, 9, 4)[pad // 16]:
            for i in range(2 if pad % 3 == 0 else 1):
                label = f"{('Drum', 'Wood', 'Bell', 'Air')[pad // 16]} {pad % 16 + 1}{'AB'[i]}"
                pack_into('<16sxBBBh', data, start+i*24, label.encode(), 95, 1+i*64,
                          64 if not i and pad % 3 == 0 else 127, -5*i)
    return data


def _images(sample):
    from PIL import Image, ImageDraw

    arrow = Image.new('RGBA', (64, 64))
    ImageDraw.Draw(arrow).polygon(
        [(8, 4), (8, 52), (21, 40), (32, 60), (41, 55), (30, 35), (49, 35)],
        fill='#6cd9ce', outline='#123247', width=3)
    png = BytesIO()
    arrow.save(png, format='PNG')
    pixel_data = png.getvalue()
    sample('cursor', 'Arrow.cur').write_bytes(
        pack('<HHHBBBBHHII', 0, 2, 1, 64, 64, 0, 0, 8, 4, len(pixel_data), 22) + pixel_data)
    sample('sgi', 'Sunset.sgi').write_bytes(_sgi(0))
    sample('sgi-rgb', 'Lagoon.rgb').write_bytes(_sgi(3))
    sample('graymap', 'Ripples.pgm').write_bytes(
        b'P5\n128 80\n255\n' + bytes(int(128 + 118*sin(((x-48)**2 + (y-40)**2)**.5/3))
                                   for y in range(80) for x in range(128)))
    rows = [''.join('+' if (x-19)**2+(y-11)**2 < 34 else '#'
                    if y > 16 + 3*sin(x/4) else '.' for x in range(32)) for y in range(32)]
    palette = ['32 32 3 1', '. c #60accb', '+ c #ffe19d', '# c #15395b']
    sample('xpm', 'Harbor.xpm').write_text('/* XPM */\nstatic char * tile[] = {\n' +
        ',\n'.join(f'"{line}"' for line in palette+rows) + '};\n')
    bits = [sum((value != '.') << i for i, value in enumerate(row[x:x+8]))
            for row in rows for x in range(0, 32, 8)]
    sample('xbm', 'Harbor.xbm').write_text(
        '#define tile_width 32\n#define tile_height 32\nstatic unsigned char tile_bits[] = {\n' +
        ', '.join(f'0x{byte:02x}' for byte in bits) + '};\n')


def raster_examples(sample):
    _images(sample)
    sample('mpc-program', 'Shoreline.pgm').write_bytes(_pads())
    sample('midi-program', 'Register.pgm').write_bytes(bytes([0xc0, 2, 0xc3, 8, 0xc0, 50, 0xc3, 91]))
    sample('scala-tuning', 'Intervals.scala').write_text('! Ratios\nFive intervals\n5\n9/8\n5/4\n3/2\n5/3\n2/1\n')
    sample('scl', 'Equal.scl').write_text('Eight equal divisions\n8\n' +
        ''.join(f'{i*150}.0\n' for i in range(1, 9)))
    sample('desktop-entry', 'Harbor.desktop').write_text(
        '[Desktop Entry]\nType=Application\nName=Harbor\nName[fr]=Le Port\nIcon=harbor\n'
        'Exec=harbor %F\nCategories=Graphics;Viewer;\nMimeType=image/png;\nActions=Gallery;\n\n'
        '[Desktop Action Gallery]\nName=Gallery\nExec=harbor --gallery\n')
    units = {
        'service': '[Service]\nType=oneshot\nExecStart=harbor --refresh\nPrivateTmp=yes',
        'socket': '[Socket]\nListenStream=/run/harbor.sock\nSocketMode=0660\nService=harbor.service',
        'timer': '[Timer]\nOnCalendar=hourly\nPersistent=yes\nUnit=harbor.service',
        'target': '[Unit]\nWants=harbor.path harbor.timer\nAfter=local-fs.target',
        'path': '[Path]\nPathChanged=/srv/harbor\nUnit=harbor.service',
        'mount': '[Mount]\nWhat=tmpfs\nWhere=/harbor\nType=tmpfs\nOptions=mode=0750,size=8M',
    }
    for kind, content in units.items():
        if kind != 'target':
            content = '[Unit]\nDescription=Harbor ' + kind + '\nAfter=local-fs.target\n\n' + content
        sample('systemd-' + kind, 'harbor.' + kind).write_text(content + '\n\n[Install]\nWantedBy=multi-user.target\n')
    sample('udev-rules', '70-harbor.rules').write_text(
        'SUBSYSTEM=="usb", ATTR{idVendor}=="ffff", MODE="0660", GROUP="harbor"\n'
        'SUBSYSTEM=="tty", KERNEL=="ttyUSB*", ATTRS{idProduct}=="abcd", SYMLINK+="harbor-%k"\n')
