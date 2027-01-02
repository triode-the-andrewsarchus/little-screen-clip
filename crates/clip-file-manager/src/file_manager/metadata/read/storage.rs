//! Archive totals and saved disk/VM structure. Ignore host paths, guest
//! devices, media attachments, and external extents.
use super::*;
use clip_file_formats::inspection::{appliance, storage, torrent_totals};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.family {
        Category::Archive => {
            let torrent = input.ext == "torrent";
            let (count, size) = if torrent {
                torrent_totals(input.file, input.cancel)?
            } else {
                super::super::super::container_preview::inventory::totals(
                    input.file,
                    &input.entry.path,
                    input.cancel,
                )?
            };
            out.number(Field::PackageCount, count);
            out.bytes(Field::Unpacked, size);
            if !torrent && input.entry.size_bytes > 0 {
                let ratio = size as f64 / input.entry.size_bytes as f64;
                out.measurement(Field::Ratio, ratio, format!("{ratio:.2}×"));
            }
        }
        Category::Vm => {
            let vm = appliance::machine(input.file, input.ext, input.cancel)?;
            out.number(Field::Systems, vm.systems);
            out.text(Field::Title, vm.name);
            out.text(Field::Guest, vm.guest);
            out.text(Field::HardwareVersion, vm.hardware);
            if let Some(n) = vm.snapshots {
                out.number(Field::Snapshots, n)
            }
            if let Some(n) = vm.cpus {
                out.number(Field::Cpus, n)
            }
            if let Some(n) = vm.ram {
                out.bytes(Field::Memory, n)
            }
        }
        _ => disk(input, out)?,
    }
    Ok(())
}

fn disk(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    // Filesystem blocks for this file only, never an external VMDK extent.
    if let Some(bytes) = input
        .file
        .metadata()
        .ok()
        .and_then(|m| m.blocks().checked_mul(512))
    {
        out.bytes(Field::Allocated, bytes);
    }
    let disk = storage::geometry(input.file, input.ext, input.cancel)?;
    out.text(Field::MediaFormat, disk.format);
    out.text(Field::PartitionTable, disk.partition_table);
    for (key, flag) in [
        (Field::Bootable, disk.bootable),
        (Field::EfiPartition, disk.efi_partition),
        (Field::ElTorito, disk.el_torito),
    ] {
        if let Some(present) = flag {
            out.flag(key, present)
        }
    }
    out.text(Field::Filesystem, disk.filesystem);
    out.text(Field::VolumeName, disk.volume);
    out.bytes(Field::Capacity, disk.capacity);
    out.text(Field::Version, disk.version);
    out.text(Field::HardwareVersion, disk.hardware);
    out.text(Field::Allocation, disk.allocation);
    if let Some(n) = disk.snapshots {
        out.number(Field::Snapshots, n)
    }
    if let Some(n) = disk.partitions {
        out.number(Field::Partitions, n)
    }
    if let Some(n) = disk.unit {
        out.bytes(Field::BlockSize, n)
    }
    Ok(())
}
