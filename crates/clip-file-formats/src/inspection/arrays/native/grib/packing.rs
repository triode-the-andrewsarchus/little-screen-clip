//! GRIB simple packing. Read at most five bytes per requested sample,
//! including fields starting between octets. No full-grid allocation.
pub(super) struct Packed<'a> {
    data: &'a [u8],
    bits: usize,
    reference: f64,
    binary: f64,
    decimal: f64,
}

impl<'a> Packed<'a> {
    pub(super) fn new(
        data: &'a [u8],
        count: usize,
        bits: u8,
        padding: u8,
        reference: f64,
        binary: i64,
        decimal: i64,
    ) -> Option<Self> {
        let bits = usize::from(bits);
        let total = count.checked_mul(bits)?.checked_add(padding.into())?;
        if bits > 32
            || padding > 15
            || total != data.len().checked_mul(8)?
            || !reference.is_finite()
            || !(-127..=127).contains(&binary)
            || !(-32..=32).contains(&decimal)
        {
            return None;
        }
        // ecCodes treats a constant field's reference as the final value.
        if bits == 0 && decimal != 0 {
            return None;
        }
        Some(Self {
            data,
            bits,
            reference,
            binary: 2f64.powi(binary as i32),
            decimal: 10f64.powi(-decimal as i32),
        })
    }

    pub(super) fn value(&self, index: usize) -> Option<f64> {
        if self.bits == 0 {
            return Some(self.reference);
        }
        let bit = index.checked_mul(self.bits)?;
        let used = bit % 8 + self.bits;
        let len = used.div_ceil(8);
        let word = self
            .data
            .get(bit / 8..)?
            .get(..len)?
            .iter()
            .fold(0u64, |acc, &byte| (acc << 8) | u64::from(byte));
        let integer = (word >> (len * 8 - used)) & ((1 << self.bits) - 1);
        Some((self.reference + integer as f64 * self.binary) * self.decimal)
    }
}
