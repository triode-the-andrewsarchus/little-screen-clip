"""Small, deterministic virtual disks for the Files guide."""
import struct
from uuid import UUID

from doc_disk_samples import atlas_volume


def guest_block():
    """One data block with an MBR and a partition containing the Atlas FAT12 volume."""
    block = bytearray(4096)
    struct.pack_into('<4xB3xII', block, 446, 1, 8, 128)
    block[510:512] = b'\x55\xaa'
    return block + atlas_volume()


def virtual_disk_examples(sample):
    guest = guest_block()

    # VDI 1.1 with one allocated 1 MiB block and seven unallocated or zero blocks.
    vdi = bytearray(1024 + (1 << 20))
    struct.pack_into('<64s4I4x256s', vdi, 0, b'<<< Oracle VM VirtualBox Disk Image >>>\n',
                     0xbeda107f, 0x10001, 384, 1, b'Atlas survey archive')
    struct.pack_into('<II12xI4xQ4I', vdi, 340, 512, 1024, 512, 8 << 20, 1 << 20, 0, 8, 1)
    vdi[392:408] = UUID('15c9c1e5-5682-4c59-9141-80f2fa28dca4').bytes_le
    struct.pack_into('<8I', vdi, 512, 0, *([0xffffffff] * 3), *([0xfffffffe] * 2),
                     0xffffffff, 0xffffffff)
    vdi[1024:1024+len(guest)] = guest
    sample('vdi', 'atlas.vdi').write_bytes(vdi)

    # Monolithic sparse disk with redundant directory and grain table.
    vmdk = bytearray(8192)
    struct.pack_into('<4sIIQQQQIQQQ5B', vmdk, 0, b'KDMV', 1, 7, 512, 8, 1, 1, 512,
                     2, 7, 16, 0, 10, 32, 13, 10)
    descriptor = (b'# Disk DescriptorFile\nversion=1\nCID=c0a57a10\nparentCID=ffffffff\n'
                  b'createType="monolithicSparse"\nRW 512 SPARSE "atlas.vmdk"\n'
                  b'ddb.adapterType = "ide"\n')
    vmdk[512:512+len(descriptor)] = descriptor
    for directory in (2, 7):
        struct.pack_into('<I', vmdk, 512 * directory, directory + 1)
        struct.pack_into('<17I', vmdk, 512 * (directory + 1), *range(16, 152, 8))
        struct.pack_into('<16I', vmdk, 512 * (directory + 1) + 128, *([1] * 16))
    sample('vmdk', 'atlas.vmdk').write_bytes(vmdk + guest)

    # QCOW2 v3 with one L1 entry and a 4 KiB cluster size.
    qcow = bytearray(5 * 4096)
    struct.pack_into('>4sI12xIQIIQQI', qcow, 0, b'QFI\xfb', 3, 12, 512 * 512, 0,
                     1, 3 * 4096, 4096, 1)
    struct.pack_into('>II', qcow, 96, 4, 104)
    struct.pack_into('>Q', qcow, 4096, 2 * 4096)
    struct.pack_into('>22H', qcow, 2 * 4096, *([1] * 22))
    copied = 1 << 63
    struct.pack_into('>Q', qcow, 3 * 4096, copied | (4 * 4096))
    for i in range(17):
        struct.pack_into('>Q', qcow, 4 * 4096 + 8 * i, copied | ((5 + i) * 4096))
    struct.pack_into('>8Q', qcow, 4 * 4096 + 8 * 24, *([1] * 8))
    sample('qcow2', 'atlas.qcow2').write_bytes(qcow + guest)
