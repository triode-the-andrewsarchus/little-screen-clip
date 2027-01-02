//! Archive totals and saved disk/VM structure. Ignore host paths, guest
//! devices, media attachments, and external extents.
use super::*;
use clip_file_formats::inspection::{appliance, storage, torrent_info};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.family {
        Category::Torrent => torrent(input, out)?,
        Category::Archive => archive(input, out)?,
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

fn torrent(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let info = torrent_info(input.file, input.cancel)?;
    out.text(Field::ContentName, info.name);
    out.text(Field::MediaFormat, info.kind);
    out.number(Field::PackageCount, info.files);
    out.bytes(Field::Payload, info.size);
    out.bytes(Field::PieceSize, info.piece);
    out.number(Field::Pieces, info.pieces);
    out.number(Field::TrackerTiers, info.tiers);
    for (field, text) in [
        (Field::InfoSha1, info.sha1),
        (Field::InfoSha256, info.sha256),
        (Field::TrackerOrigin, info.tracker),
        (Field::SavedWith, info.client),
    ] {
        if let Some(value) = text {
            out.text(field, value);
        }
    }
    if let Some(date) = info.created {
        out.timestamp(Field::TorrentCreated, date);
    }
    if let Some(private) = info.private {
        out.flag(Field::Private, private);
    }
    Ok(())
}

fn archive(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let info = crate::file_manager::container_preview::inventory::properties::read(
        input.file,
        &input.entry.path,
        input.ext,
        input.cancel,
    )?;
    if let Some(counts) = info.totals {
        out.number(Field::PackageCount, counts.files);
        out.number(Field::Directories, counts.directories);
        out.bytes(Field::Unpacked, counts.size);
        if input.entry.size_bytes > 0 {
            let ratio = counts.size as f64 / input.entry.size_bytes as f64;
            out.measurement(Field::Ratio, ratio, format!("{ratio:.2}×"));
        }
    }
    for (key, flag) in [
        (Field::Encrypted, info.encrypted),
        (Field::Multipart, info.multipart),
        (Field::SolidArchive, info.solid),
    ] {
        if let Some(value) = flag {
            out.flag(key, value);
        }
    }
    if let Some(comment) = info.comment {
        out.flag(Field::HasComment, !comment.is_empty());
        out.text(Field::ArchiveComment, comment);
    }
    for (key, values) in [
        (Field::Compression, info.methods),
        (Field::Cipher, info.ciphers),
        (Field::Integrity, info.checks),
    ] {
        out.text(key, values.into_iter().collect::<Vec<_>>().join(", "));
    }
    Ok(())
}

pub(super) fn application(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let extension = little_clip_core::file_format::inspection_extension(&input.entry.path);
    let info = clip_file_formats::inspection::package_info(
        input.file,
        extension.as_deref().unwrap_or(input.ext),
        input.cancel,
    )?;
    out.text(Field::PackageName, info.name);
    out.text(Field::Version, info.version);
    out.text(Field::BuildNumber, info.build);
    out.text(Field::Architecture, info.architecture);
    out.text(Field::License, info.license);
    out.text(Field::Vendor, info.vendor);
    out.text(Field::Description, info.description);
    out.text(Field::MinimumOs, info.minimum);
    if let Some(n) = info.size {
        out.bytes(Field::InstalledSize, n);
    }
    if let Some(n) = info.dependencies {
        out.number(Field::Dependencies, n);
    }
    Ok(())
}
