//! VirtualBox VDI 1.1. See https://github.com/qemu/qemu/blob/master/block/vdi.c
use super::*;

pub(super) fn read(disk: &mut Disk<'_>, report: &mut Report) -> Result<Allocation> {
    let h = disk.fetch(0, SECTOR)?;
    describe(&h, report)?;
    let mut map = Allocation::new(le64(&h, 368))?;
    let BlockTable {
        block,
        extra,
        blocks,
        allocated,
        table,
        data,
    } = BlockTable::parse(&h, map.size, report, disk)?;
    let gap = if le32(&h, 76) >= 3 {
        "Backing"
    } else {
        "Unmapped"
    };
    let indices = disk.fetch(table, blocks.min(1 << 22) * 4)?;
    for index in indices.as_chunks::<4>().0 {
        if !map.scanning() {
            break;
        }
        disk.check()?;
        match u64::from(le32(index, 0)) {
            0xffff_ffff => map.push(block, gap),
            0xffff_fffe => map.push(block, "Zero"),
            n if n < allocated => map.plain(disk, data + n * (block + extra) + extra, block)?,
            _ => return Err("Invalid VDI block index".into()),
        }
    }
    Ok(map)
}

struct BlockTable {
    block: u64,
    extra: u64,
    blocks: u64,
    allocated: u64,
    table: u64,
    data: u64,
}

impl BlockTable {
    fn parse(h: &[u8], size: u64, report: &mut Report, disk: &Disk<'_>) -> Result<Self> {
        let block = u64::from(le32(h, 376));
        let extra = u64::from(le32(h, 380));
        let blocks = u64::from(le32(h, 384));
        let allocated = u64::from(le32(h, 388));
        let table = u64::from(le32(h, 340));
        let data = u64::from(le32(h, 344));
        if block < SECTOR
            || !block.is_power_of_two()
            || blocks != size.div_ceil(block)
            || allocated > blocks
            || table < 72 + u64::from(le32(h, 72))
            || data < table + blocks * 4
        {
            return Err("Invalid VDI block geometry".into());
        }
        let total = allocated
            .checked_mul(block + extra)
            .ok_or("VDI size overflow")?;
        disk.fits(data, total)?;
        report.row(
            "Blocks",
            format!("{allocated} / {blocks} allocated"),
            format!(
                "{} per block · {extra} extra bytes per block · {} bytes per sector",
                format_size(block),
                le32(h, 360)
            ),
        );
        Ok(Self {
            block,
            extra,
            blocks,
            allocated,
            table,
            data,
        })
    }
}

pub(super) fn geometry(disk: &mut Disk<'_>) -> Result<Geometry> {
    let h = disk.fetch(0, SECTOR)?;
    let mut report = Report::default();
    let kind = describe(&h, &mut report)?;
    Ok(Geometry {
        format: report.title,
        capacity: le64(&h, 368),
        unit: Some(u64::from(le32(&h, 376))).filter(|n| *n > 0),
        version: "1.1".into(),
        allocation: kind.into(),
        ..Default::default()
    })
}

fn describe(h: &[u8], report: &mut Report) -> Result<&'static str> {
    if le32(h, 64) != 0xbeda_107f || le32(h, 68) != 0x0001_0001 || le32(h, 72) < 384 {
        return Err("Expected a VirtualBox VDI 1.1 header".into());
    }
    let kind = match le32(h, 76) {
        1 => "Dynamic",
        2 => "Fixed",
        3 => "Undo",
        4 => "Differencing",
        _ => return Err("Unknown VDI image type".into()),
    };
    report.title = format!("VirtualBox VDI · {kind}");
    report.row("Image UUID", uuid(&h[392..408]), text(&h[..64]));
    if h[424..440] != [0; 16] {
        report.row("Parent UUID", uuid(&h[424..440]), "Parent disk not opened");
    }
    let description = text(&h[84..340]);
    if !description.is_empty() {
        report.row("Description", description, "");
    }
    Ok(kind)
}

fn uuid(b: &[u8]) -> String {
    let tail = u64::from_be_bytes(b[8..].try_into().unwrap());
    format!(
        "{:08x}-{:02x}{:02x}-{:02x}{:02x}-{:04x}-{:012x}",
        le32(b, 0),
        b[5],
        b[4],
        b[7],
        b[6],
        tail >> 48,
        tail & 0xffff_ffff_ffff
    )
}
