//! Flattened Device Tree v16/v17. All offsets and tokens are big-endian.
use super::{tree::Tree, *};
use std::fmt::Write;

const TRUNCATED: &str = "Truncated flattened device tree";

fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    data.split_off(..n).ok_or_else(|| TRUNCATED.into())
}

fn word(data: &mut &[u8]) -> Result<u32, String> {
    let (word, rest) = data.split_first_chunk().ok_or(TRUNCATED)?;
    *data = rest;
    Ok(u32::from_be_bytes(*word))
}

fn name(bytes: &[u8]) -> Result<&str, String> {
    let len = bytes
        .iter()
        .take(513)
        .position(|&b| b == 0)
        .ok_or("Invalid DTB name")?;
    std::str::from_utf8(&bytes[..len]).map_err(|e| e.to_string())
}

pub(in crate::inspection) fn parse(bytes: &[u8], cancel: &AtomicBool) -> Result<Report, String> {
    let header = bytes
        .as_chunks::<4>()
        .0
        .first_chunk::<10>()
        .ok_or(TRUNCATED)?;
    let [
        magic,
        total,
        structure,
        strings,
        reservations,
        version,
        compat,
        cpu,
        strings_size,
        struct_size,
    ] = header.map(|word| u32::from_be_bytes(word) as usize);
    let size = match version {
        16 => strings.saturating_sub(structure),
        17 => struct_size,
        _ => return Err(format!("Unsupported DTB version {version}")),
    };
    if magic != u32::from_be_bytes(MAGIC) as usize
        || compat > version
        || reservations < 40
        || !reservations.is_multiple_of(8)
        || !structure.is_multiple_of(4)
    {
        return Err("Invalid DTB header or alignment".into());
    }
    let blob = bytes.get(..total).ok_or(TRUNCATED)?;
    let map = blob.get(reservations..structure).ok_or(TRUNCATED)?;
    let mut data = blob.get(structure..strings).ok_or(TRUNCATED)?;
    let pool = blob
        .get(strings..)
        .and_then(|s| s.get(..strings_size))
        .ok_or(TRUNCATED)?;
    let mut tree = Tree::default();
    let _ = write!(tree.notes, "\nDTB v{version} · boot CPU {cpu}");
    reserved(&mut tree, map)?;
    tokens(&mut tree, take(&mut data, size)?, pool, cancel)?;
    tree.finish("dtb", cancel)
}

fn reserved(tree: &mut Tree, map: &[u8]) -> Result<(), String> {
    for [addr, len] in map.as_chunks::<8>().0.as_chunks::<2>().0 {
        let (addr, len) = (u64::from_be_bytes(*addr), u64::from_be_bytes(*len));
        if addr == 0 && len == 0 {
            return Ok(());
        }
        if tree.notes.len() > 4096 {
            tree.partial = true;
        } else {
            let _ = write!(tree.notes, "\nReserved {addr:#x} · size {len:#x}");
        }
    }
    Err("Unterminated DTB reservation map".into())
}

fn tokens(
    tree: &mut Tree,
    mut data: &[u8],
    pool: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut root = false;
    let mut done = false;
    let mut closed = false;
    loop {
        check(cancel)?;
        match word(&mut data)? {
            1 if !done => {
                let unit = name(data)?;
                if root == unit.is_empty() {
                    return Err("Invalid DTB root name".into());
                }
                tree.begin(if root { unit } else { "/" })?;
                root = true;
                closed = false;
                take(&mut data, (unit.len() + 1).next_multiple_of(4))?;
            }
            2 => {
                done = tree.end()?;
                closed = true;
            }
            3 if !closed => {
                property(tree, &mut data, pool)?;
            }
            4 => {}
            9 if data.is_empty() && done => return Ok(()),
            _ => return Err("Invalid DTB structure token or ordering".into()),
        }
    }
}

fn property(tree: &mut Tree, data: &mut &[u8], pool: &[u8]) -> Result<(), String> {
    let len = word(data)? as usize;
    let offset = word(data)? as usize;
    let key = name(
        pool.get(offset..)
            .ok_or("Invalid DTB property name offset")?,
    )?;
    let value = take(data, len)?;
    take(data, (4 - len % 4) % 4)?;
    let text = format_value(key, value, tree);
    tree.property(key, &text)
}

// DTBs carry no property type tag. Keep unknown binary values as cells/bytes.
fn format_value(key: &str, bytes: &[u8], tree: &mut Tree) -> String {
    if bytes.is_empty() {
        return "present".into();
    }
    if bytes.len() > 4096 {
        tree.partial = true;
        return format!("{} bytes · data omitted", bytes.len());
    }
    if !matches!(
        key,
        "reg" | "ranges" | "dma-ranges" | "phandle" | "linux,phandle" | "clocks" | "interrupts"
    ) && let Some(s) = bytes.strip_suffix(&[0])
        && !key.starts_with('#')
        && s.iter().any(|&b| b != 0)
        && s.iter()
            .all(|&b| b == 0 || b == b' ' || b.is_ascii_graphic())
    {
        return s
            .split(|&b| b == 0)
            .map(|s| format!("{:?}", String::from_utf8_lossy(s)))
            .collect::<Vec<_>>()
            .join(", ");
    }
    if bytes.len().is_multiple_of(4) {
        let values = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| format!("{:#x}", u32::from_be_bytes(*b)))
            .collect::<Vec<_>>();
        format!("<{}>", values.join(" "))
    } else {
        format!("{bytes:02x?}")
    }
}
