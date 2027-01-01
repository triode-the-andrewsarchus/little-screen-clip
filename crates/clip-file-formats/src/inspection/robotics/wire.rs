//! One bounded cursor for ROS 1, ROS 2 CDR and little-endian bag records.
//! CDR alignment starts *after* the encapsulation header, including in arrays.
pub(super) struct Wire<'a> {
    bytes: &'a [u8],
    offset: usize,
    alignment: usize,
    little: bool,
}
impl<'a> Wire<'a> {
    pub fn plain(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            offset: 0,
            alignment: 1,
            little: true,
        }
    }
    pub fn cdr(bytes: &'a [u8]) -> Option<Self> {
        let [0, id, _, _] = *bytes.first_chunk::<4>()? else {
            return None;
        };
        let alignment = match id {
            0 | 1 => 8,
            6 | 7 => 4,
            _ => return None,
        };
        Some(Self {
            bytes: &bytes[4..],
            offset: 0,
            alignment,
            little: id % 2 == 1,
        })
    }
    pub fn ros1(&self) -> bool {
        self.alignment == 1
    }
    pub fn big_endian(&self) -> bool {
        !self.little
    }
    pub fn rest(&self) -> &'a [u8] {
        &self.bytes[self.offset..]
    }
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let data = self.rest().get(..n)?;
        self.offset += n;
        Some(data)
    }
    pub fn aligned(&mut self, size: usize, n: usize) -> Option<&'a [u8]> {
        let alignment = self.alignment.min(size);
        self.take(self.offset.next_multiple_of(alignment) - self.offset)?;
        self.take(n.checked_mul(size)?)
    }
    fn number<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut value: [u8; N] = self.aligned(N, 1)?.try_into().ok()?;
        if !self.little {
            value.reverse()
        }
        Some(value)
    }
    pub fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.number()?))
    }
    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.number()?))
    }
    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.number()?))
    }
    pub fn f32(&mut self) -> Option<f32> {
        Some(f32::from_bits(self.u32()?))
    }
    pub fn f64(&mut self) -> Option<f64> {
        Some(f64::from_bits(self.u64()?))
    }
    pub fn sequence(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    pub fn count(&mut self, max: usize) -> Option<usize> {
        let n = self.u32()? as usize;
        (n <= max).then_some(n)
    }
    pub fn text(&mut self) -> Option<&'a str> {
        let s = self.sequence()?;
        if s.len() > 4096 {
            return None;
        }
        let s = if self.ros1() {
            s
        } else {
            s.strip_suffix(&[0])?
        };
        std::str::from_utf8(s).ok()
    }
    pub fn timestamp(&mut self) -> Option<u64> {
        let s = u64::from(self.u32()?);
        let ns = u64::from(self.u32()?);
        (ns < 1_000_000_000).then_some(s * 1_000_000_000 + ns)
    }
}
