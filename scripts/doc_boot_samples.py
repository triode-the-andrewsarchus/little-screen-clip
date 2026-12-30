"""Small, inert boot format examples for the live Files guides."""
import gzip
import lzma
import struct
import zlib


def kernel_elf(revised=False):
    """An ELF section table with named ranges and no loadable segments."""
    base = 0xffffffff81000000
    code = [('start_kernel', 96), ('mount_root', 128), ('rest_init', 64)]
    if revised:
        code = [('start_kernel', 160), ('mount_root', 128), ('load_console', 40)]
    strings = bytearray(1)
    symbols = bytearray(24)
    length = 0
    for name, size in code:
        symbols.extend(struct.pack('<IBBHQQ', len(strings), 0x12, 0, 1, base + length, size))
        strings.extend(name.encode() + b'\0')
        length += size
    names = b'\0.text\0.rodata\0.bss\0.modinfo\0.symtab\0.strtab\0.shstrtab\0'
    data = bytearray(64)
    headers = bytearray(64)

    def section(name, kind, flags, address, payload, link=0, info=0, stride=0):
        headers.extend(struct.pack('<IIQQQQIIQQ', names.index(name), kind, flags,
                                   address, len(data), len(payload), link, info, 1, stride))
        if kind != 8:
            data.extend(payload)

    section(b'.text', 1, 6, base, bytes(length))
    section(b'.rodata', 1, 2, base + 384, bytes(64 if revised else 120))
    section(b'.bss', 8, 3, base + 512, bytes(256))
    drivers = b'serial.license=GPL\0' + (b'console.license=GPL\0' if revised else b'')
    section(b'.modinfo', 1, 0, 0, drivers)
    section(b'.symtab', 2, 0, 0, symbols, 6, 1, 24)
    section(b'.strtab', 3, 0, 0, strings)
    section(b'.shstrtab', 3, 0, 0, names)
    data.extend(bytes(-len(data) % 8))
    struct.pack_into('<16sHHIQQQIHHHHHH', data, 0, b'\x7fELF\2\1\1', 2, 62, 1,
                     base, 0, len(data), 0, 64, 0, 0, 64, 8, 7)
    return data + headers


def boot_image(payload):
    setup = bytearray(2560)
    setup[510:512] = b'\x55\xaa'
    setup[514:518] = b'HdrS'
    struct.pack_into('<H', setup, 0x206, 0x20f)
    struct.pack_into('<H', setup, 0x20e, 0x80)
    setup[0x280:0x290] = b'6.12.4-coast\0'.ljust(16, b'\0')
    setup[0x211] = setup[0x236] = 1
    struct.pack_into('<II', setup, 0x248, 512, len(payload))
    return setup + bytes(512) + payload


def cpio(files):
    archive = bytearray()
    for i, (path, content) in enumerate([*files, ('TRAILER!!!', b'')]):
        fields = (i, 0o100644, 0, 0, 1, 0, len(content), 0, 0, 0, 0, len(path) + 1, 0)
        archive.extend(b'070701' + ''.join(f'{n:08x}' for n in fields).encode())
        archive.extend(path.encode() + b'\0')
        archive.extend(bytes(-len(archive) % 4))
        archive.extend(content)
        archive.extend(bytes(-len(archive) % 4))
    return archive


def ramdisk(revised):
    prefix = 'lib/modules/6.12-coast/'
    files = [('init', bytes(840)), ('etc/hostname', b'coast\n'),
             (prefix + 'kernel/fs/ext4.ko', bytes(2880 if revised else 1920)),
             (prefix + 'modules.builtin', b'kernel/drivers/serial.ko\n')]
    if revised:
        files.append((prefix + 'kernel/usb/console.ko', bytes(1160)))
    return cpio(files)


def board_examples(sample):
    for key, name, magic in [('arm-image', 'Image', b'ARMd'),
                             ('riscv-image', 'Image-riscv', b'RSC\x05')]:
        image = bytearray(8192)
        struct.pack_into('<QQ', image, 8, 0x80000, 16384)
        image[56:60] = magic
        if key == 'riscv-image':
            image[32] = 2
            image[48:53] = b'RISCV'
        sample(key, name).write_bytes(image)
    arm = bytearray(4096)
    struct.pack_into('<III', arm, 36, 0x016f2818, 0, len(arm))
    sample('zimage', 'zImage').write_bytes(arm)
    header = bytearray(struct.pack('>7I4B32s', 0x27051956, 0, 0, len(arm), 0x80008000,
                                   0x80008000, zlib.crc32(arm), 5, 2, 2, 0, b'Coast ARM'))
    struct.pack_into('>I', header, 4, zlib.crc32(header))
    sample('uimage', 'uImage').write_bytes(header + arm)
    mlo = bytearray(520 + 1024)
    mlo[20:30] = b'CHSETTINGS'
    struct.pack_into('<II', mlo, 512, 1032, 0x402f0400)
    sample('mlo', 'MLO').write_bytes(mlo)
    spl = bytearray(2048)
    spl[4:12] = b'eGON.BT0'
    struct.pack_into('<I', spl, 16, 1024)
    sample('spl', 'SPL').write_bytes(spl)
    sample('uboot', 'u-boot.bin').write_bytes(bytes(256) + b'U-Boot 2025.01 (Coast demo)\0')


def boot_examples(sample):
    elf = kernel_elf()
    path = sample('vmlinux', 'vmlinux')
    path.write_bytes(elf)
    path.with_name('vmlinux-new').write_bytes(kernel_elf(True))
    sample('bzimage', 'bzImage').write_bytes(boot_image(gzip.compress(elf, mtime=0)))
    sample('vmlinuz', 'vmlinuz-coast').write_bytes(boot_image(lzma.compress(elf)))
    sample('system-map', 'System.map').write_text(
        'ffffffff81000000 T start_kernel\nffffffff81000060 T mount_root\n'
        'ffffffff810000e0 t rest_init\nffffffff81000180 R banner\n'
        'ffffffff81000200 B boot_buffer\nffffffff810002f0 b timer\n')
    initial = sample('initrd', 'initrd.img')
    initial.write_bytes(lzma.compress(ramdisk(False)))
    early = cpio([('kernel/x86/microcode/early.bin', bytes(1024))])
    layered = early + gzip.compress(ramdisk(True), mtime=0)
    sample('initramfs', 'initramfs-coast.img').write_bytes(layered)
    initial.with_name('initramfs-new.img').write_bytes(layered)
    sample('limine', 'limine.conf').write_text(
        'timeout: 5\ninterface_resolution: 1280x720\n/+Coast\n'
        '//Linux\n protocol: linux\n path: boot():/vmlinuz-coast\n'
        ' module_path: boot():/initramfs-coast.img\n cmdline: quiet ro\n'
        '//Rescue\n protocol: linux\n path: boot():/bzImage\n cmdline: single\n'
        '/EFI shell\n protocol: efi\n path: boot():/EFI/shell.efi\n')
    board_examples(sample)
