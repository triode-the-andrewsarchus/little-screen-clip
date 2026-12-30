//! PADS SDB data following the placement tables. Directory lengths in
//! the paged sections count *pages*, not bytes. Require a coherent end
//! marker before exposing the resulting slices to the geometry readers.
//! Section layout reference: Pomelo Desktop's pomelo-import PADS reader.
use super::{Sections, take, word};

const PAGED: [usize; 9] = [65, 66, 45, 46, 47, 48, 41, 42, 74];

impl<'a> Sections<'a> {
    pub(super) fn count(&self, i: usize) -> usize {
        word(self.directory, 10 + 16 * i)
    }
    pub(super) fn version(&self) -> u16 {
        u16::from_le_bytes([self.directory[2], self.directory[3]])
    }
    pub(super) fn bottom(&self) -> usize {
        self.count(63)
    }
    pub(super) fn layer_name(&self, source: usize) -> Option<String> {
        let last = self.bottom();
        if !(1..=last).contains(&source) {
            return None;
        }
        Some(if source == 1 {
            "Top copper".into()
        } else if source == last {
            "Bottom copper".into()
        } else {
            format!("Inner {source}")
        })
    }

    fn length(&self, i: usize) -> usize {
        word(self.directory, 14 + 16 * i)
    }

    /// Section 26 finishes with a group of page descriptors for each paged table.
    fn page_lengths(&self, sizes: &mut [usize]) -> Result<(), String> {
        let pages = self.records::<12>(26)?;
        let mut end = pages.len();
        let older = self.version() == 0x2021;
        for (&id, stride) in PAGED
            .iter()
            .zip([
                28,
                if older { 28 } else { 280 },
                124,
                40,
                24,
                if older { 856 } else { 864 },
                188,
                80,
                276,
            ])
            .rev()
        {
            let Some(size) = sizes.get_mut(id) else {
                continue;
            };
            let count = self.length(id);
            let start = end
                .checked_sub(count)
                .ok_or("PADS page directory underflow")?;
            let records = pages[start..end]
                .iter()
                .try_fold(0usize, |n, page| n.checked_add(word(page, 8)));
            *size = records
                .and_then(|n| n.checked_mul(stride))
                .ok_or("Invalid PADS page length")?;
            end = start;
        }
        Ok(())
    }

    fn adjust_lengths(&self, sizes: &mut [usize]) -> Result<(), String> {
        self.page_lengths(sizes)?;
        // Display settings straddle two directory entries. Layer records
        // are preceded by a 12-byte header outside the reported byte count.
        sizes[69] = sizes[69]
            .checked_add(12)
            .ok_or("PADS layer length overflow")?;
        sizes[70] = 4;
        sizes[71] = sizes[71]
            .checked_sub(4)
            .ok_or("Missing PADS display parameters")?;
        Ok(())
    }

    pub(super) fn layout(&mut self, bytes: &'a [u8]) -> Result<(), String> {
        let n = self.data.len();
        if !(74..=75).contains(&n) {
            return Err("Unsupported PADS section count".into());
        }
        // Earlier sections were already checked and sliced by open.
        let offset = self.directory.len() + self.data.iter().map(|d| d.len()).sum::<usize>();
        let mut tail = bytes
            .get(offset..word(bytes, bytes.len() - 4))
            .ok_or("Invalid PADS data range")?;
        let mut sizes: Vec<_> = (0..n).map(|i| self.length(i)).collect();
        for (item, &len) in self.data[24..28].iter_mut().zip(&sizes[24..28]) {
            *item = take(&mut tail, len)?;
        }
        self.adjust_lengths(&mut sizes)?;
        for id in [29, 41, 42, 45, 46, 47, 48, 49] {
            self.data[id] = take(&mut tail, sizes[id])?;
        }
        let live = self.data[46]
            .as_chunks::<40>()
            .0
            .iter()
            .filter(|row| row[3] & 128 == 0 && word(row.as_slice(), 4) != 0)
            .count();
        take(&mut tail, 4 * live)?;
        // The net rule data (51) physically precedes table 50.
        for id in [51, 50].into_iter().chain(52..n) {
            self.data[id] = take(&mut tail, sizes[id])?;
        }
        if tail.get(5..13) != Some(b"PowerSYS") || tail.get(4) != Some(&8) {
            return Err("PADS layout boundary mismatch".into());
        }
        Ok(())
    }
}
