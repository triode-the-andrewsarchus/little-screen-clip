//! UF2 blocks are numbered independently for each board family.
use super::{AtomicBool, Image, Result, check};
use md5::{Digest, Md5};
use std::collections::{BTreeMap, BTreeSet};

const COMMENT: u32 = 1;
const CONTAINER: u32 = 0x1000;
const FAMILY: u32 = 0x2000;
const MD5: u32 = 0x4000;
const TAGS: u32 = 0x8000;

#[derive(Default)]
struct Target {
    image: Image,
    expected: usize,
    numbers: BTreeSet<u32>,
    comments: usize,
    regions: BTreeMap<(u64, usize), [u8; 16]>,
    tags: BTreeSet<(u32, Vec<u8>)>,
}

// All reads are from a complete block, a validated tag or a 24-byte region.
fn field(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

pub(super) fn decode(data: &[u8], cancel: &AtomicBool) -> Result<Vec<Image>> {
    let (blocks, rest) = data.as_chunks::<512>();
    if blocks.is_empty() || !rest.is_empty() {
        return Err("UF2 requires complete 512-byte blocks".into());
    }
    let mut targets = BTreeMap::<Option<u32>, Target>::new();
    for (index, block) in blocks.iter().enumerate() {
        check(cancel)?;
        let flags = field(block, 8);
        let family = (flags & FAMILY != 0).then(|| field(block, 28));
        let target = targets.entry(family).or_default();
        target
            .block(block, flags)
            .map_err(|e| format!("UF2 block {} · {e}", index + 1))?;
        if targets.len() > 64 {
            return Err("UF2 exceeds 64 target families".into());
        }
    }
    targets
        .into_iter()
        .map(|(family, target)| target.finish(family, cancel))
        .collect()
}

impl Target {
    fn block(&mut self, block: &[u8; 512], flags: u32) -> Result<()> {
        if field(block, 0) != 0x0A324655
            || field(block, 4) != 0x9E5D5157
            || field(block, 508) != 0x0AB16F30
        {
            return Err("Invalid UF2 magic".into());
        }
        if flags & CONTAINER != 0 {
            return Err(
                "UF2 file containers have file offsets instead of firmware addresses".into(),
            );
        }
        if flags & !(COMMENT | FAMILY | MD5 | TAGS) != 0 {
            return Err(format!("Unsupported flags 0x{flags:08X}"));
        }
        let index = field(block, 20);
        let count = field(block, 24);
        if index >= count || !self.numbers.insert(index) {
            return Err(format!("Invalid or duplicate block number {index}"));
        }
        if self.expected != 0 && self.expected != count as usize {
            return Err("Inconsistent UF2 block counts".into());
        }
        self.expected = count as usize;
        let len = field(block, 16) as usize;
        if !(1..=476).contains(&len) {
            return Err("Invalid UF2 payload length".into());
        }
        self.metadata(block, flags, 32 + len)?;
        if flags & COMMENT != 0 {
            self.comments += 1;
            return Ok(());
        }
        let address = u64::from(field(block, 12));
        if address + len as u64 > 1 << 32 {
            return Err("Payload exceeds the UF2 address space".into());
        }
        self.image.append(address, &block[32..32 + len])
    }

    fn metadata(&mut self, block: &[u8], flags: u32, end: usize) -> Result<()> {
        let mut limit = 508;
        if flags & MD5 != 0 {
            limit -= 24;
            if end > limit {
                return Err("Payload overlaps the MD5 region descriptor".into());
            }
            // Older esptool files put the descriptor immediately after short
            // payloads, before zero padding. Check for an exact payload match.
            if flags & TAGS == 0
                && field(block, end) == field(block, 12)
                && field(block, end + 4) == field(block, 16)
                && block[end + 24..508].iter().all(|b| *b == 0)
            {
                limit = end;
            }
            let start = u64::from(field(block, limit));
            let length = field(block, limit + 4) as usize;
            if length == 0 || start + length as u64 > 1 << 32 {
                return Err("Invalid MD5 address range".into());
            }
            let digest = block[limit + 8..limit + 24].try_into().unwrap();
            if let Some(previous) = self.regions.insert((start, length), digest)
                && previous != digest
            {
                return Err("Conflicting checksums for the same UF2 region".into());
            }
        }
        if flags & TAGS != 0 {
            self.extension_tags(&block[end..limit])?;
        }
        Ok(())
    }

    fn extension_tags(&mut self, mut bytes: &[u8]) -> Result<()> {
        while bytes.len() >= 4 {
            let header = field(bytes, 0);
            if header == 0 {
                return Ok(());
            }
            let len = bytes[0] as usize;
            let padded = len.next_multiple_of(4);
            if len < 4 || padded > bytes.len() {
                return Err("Invalid UF2 extension tag length".into());
            }
            self.tags.insert((header >> 8, bytes[4..len].to_vec()));
            if self.tags.len() > 64 {
                return Err("Too many distinct UF2 extension tags".into());
            }
            bytes = &bytes[padded..];
        }
        Err("Missing UF2 extension tag terminator".into())
    }

    fn finish(mut self, family: Option<u32>, cancel: &AtomicBool) -> Result<Image> {
        if self.numbers.len() != self.expected {
            return Err(format!(
                "Incomplete UF2 image · found {} of {} blocks",
                self.numbers.len(),
                self.expected
            ));
        }
        let image = &mut self.image;
        image.family = family;
        image.records = self.expected;
        image.normalize(cancel)?;
        image.notes.push((
            "UF2 blocks",
            format!(
                "{} data · {} non-flash · complete",
                self.expected - self.comments,
                self.comments
            ),
        ));
        for (tag, data) in self.tags {
            let note = match tag {
                0x9fc7bc => (
                    "Version",
                    String::from_utf8_lossy(&data).escape_debug().to_string(),
                ),
                0x650d9d => (
                    "Device",
                    String::from_utf8_lossy(&data).escape_debug().to_string(),
                ),
                0x0be9f7 if data.len() == 4 => ("Page size", format!("{} B", field(&data, 0))),
                0xb46db0 => {
                    image.unchecked = true;
                    (
                        "SHA-2 tag",
                        format!("{} B · coverage unspecified", data.len()),
                    )
                }
                _ => ("Extension tag", format!("0x{tag:06X} · {} B", data.len())),
            };
            image.notes.push(note);
        }
        if !self.regions.is_empty() {
            verify(image, self.regions, cancel)?;
        }
        Ok(self.image)
    }
}

fn verify(
    image: &mut Image,
    regions: BTreeMap<(u64, usize), [u8; 16]>,
    cancel: &AtomicBool,
) -> Result<()> {
    // Repeated or deliberately overlapping checksum regions must not lead to
    // unbounded rehashing. The budget is proportional to the physical blocks.
    let mut budget = image.records * 1024;
    let mut verified = 0;
    let mut unavailable = 0;
    for ((address, length), digest) in regions {
        check(cancel)?;
        let index = image
            .segments
            .partition_point(|segment| segment.end() <= address);
        let data = image
            .segments
            .get(index)
            .filter(|s| address >= s.address)
            .and_then(|s| s.bytes[(address - s.address) as usize..].get(..length));
        let Some(data) = data else {
            unavailable += 1;
            image.unchecked = true;
            continue;
        };
        budget = budget
            .checked_sub(length)
            .ok_or("UF2 checksum work limit exceeded")?;
        if Md5::digest(data)[..] != digest {
            return Err(format!("UF2 MD5 checksum mismatch at 0x{address:08X}"));
        }
        verified += 1;
    }
    image.notes.push((
        "MD5 regions",
        format!("{verified} verified · {unavailable} unavailable"),
    ));
    Ok(())
}
