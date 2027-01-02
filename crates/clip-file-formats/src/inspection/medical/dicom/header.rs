//! Read only a small set of image attributes. The DICOM encoding crate
//! handles VR lengths and the implicit dictionary. Never allocate a value
//! from the declared size of an unselected element.
use super::{File, Tag, tags};
use dicom_core::header::DataElementHeader;
use dicom_encoding::decode::{self, Decode, explicit_be::ExplicitVRBigEndianDecoder};
use std::{collections::BTreeMap, os::unix::fs::FileExt};

const HEADER_LIMIT: u64 = 16 << 20;
const ITEM: Tag = Tag(0xfffe, 0xe000);
const END_ITEM: Tag = Tag(0xfffe, 0xe00d);
const END_SEQUENCE: Tag = Tag(0xfffe, 0xe0dd);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Syntax {
    Implicit,
    Little,
    Big,
    Rle,
    Jpeg,
    Jpeg2000,
    JpegLs,
}

impl Syntax {
    fn transfer(uid: &str) -> Result<Self, String> {
        match uid.strip_prefix("1.2.840.10008.1.2") {
            Some("") => Ok(Self::Implicit),
            Some(".1") => Ok(Self::Little),
            Some(".2") => Ok(Self::Big),
            Some(".5") => Ok(Self::Rle),
            Some(".4.50" | ".4.51" | ".4.57" | ".4.70") => Ok(Self::Jpeg),
            Some(".4.90" | ".4.91") => Ok(Self::Jpeg2000),
            Some(".4.80" | ".4.81") => Ok(Self::JpegLs),
            _ => Err("Unsupported DICOM transfer syntax".into()),
        }
    }
    fn element(self, data: &[u8]) -> Result<(DataElementHeader, usize), String> {
        let mut bytes = data;
        match self {
            Self::Implicit => decode::default_reader().decode_header(&mut bytes),
            Self::Big => ExplicitVRBigEndianDecoder::default().decode_header(&mut bytes),
            _ => decode::file_header_decoder().decode_header(&mut bytes),
        }
        .map_err(|_| "Invalid DICOM element header".into())
    }
}

pub(super) struct Attributes {
    pub syntax: Syntax,
    pub offset: u64,
    pub length: u32,
    pub pixel_tag: Tag,
    pub pixel_vr: dicom_core::header::VR,
    fields: BTreeMap<Tag, Vec<u8>>,
}

impl Attributes {
    pub fn text(&self, tag: Tag) -> Option<&str> {
        let text = std::str::from_utf8(self.fields.get(&tag)?)
            .ok()?
            .trim_matches([' ', '\0']);
        (!text.is_empty()).then_some(text)
    }
    pub fn number<T: std::str::FromStr>(&self, tag: Tag) -> Option<T> {
        self.text(tag)?.split('\\').next()?.trim().parse().ok()
    }
    pub fn decimals<const N: usize>(&self, tag: Tag) -> Option<[f32; N]> {
        let mut values = self.text(tag)?.split('\\');
        let mut array = [0.; N];
        for item in &mut array {
            *item = values.next()?.trim().parse::<f32>().ok()?;
        }
        (values.next().is_none() && array.iter().all(|n| n.is_finite())).then_some(array)
    }
    pub fn short(&self, tag: Tag) -> Option<u16> {
        let v = self.fields.get(&tag)?.as_slice().try_into().ok()?;
        Some(if self.syntax == Syntax::Big {
            u16::from_be_bytes(v)
        } else {
            u16::from_le_bytes(v)
        })
    }
}

/// Image reads never request demographics or free text. Only explicit
/// inventory columns can extend this list. UIDs are for local grouping.
const KEEP: &[Tag] = &[
    tags::MODALITY,
    tags::SOP_INSTANCE_UID,
    tags::STUDY_INSTANCE_UID,
    tags::SERIES_INSTANCE_UID,
    tags::FRAME_OF_REFERENCE_UID,
    tags::INSTANCE_NUMBER,
    tags::IMAGE_ORIENTATION_PATIENT,
    tags::IMAGE_POSITION_PATIENT,
    tags::PIXEL_SPACING,
    tags::SLICE_THICKNESS,
    tags::SPACING_BETWEEN_SLICES,
    tags::GRID_FRAME_OFFSET_VECTOR,
    tags::ROWS,
    tags::COLUMNS,
    tags::SAMPLES_PER_PIXEL,
    tags::PLANAR_CONFIGURATION,
    tags::PHOTOMETRIC_INTERPRETATION,
    tags::BITS_ALLOCATED,
    tags::BITS_STORED,
    tags::HIGH_BIT,
    tags::PIXEL_REPRESENTATION,
    tags::NUMBER_OF_FRAMES,
    tags::RESCALE_SLOPE,
    tags::RESCALE_INTERCEPT,
    tags::WINDOW_CENTER,
    tags::WINDOW_WIDTH,
    tags::VOILUT_FUNCTION,
];

struct Reader<'a> {
    file: &'a File,
    at: u64,
    syntax: Syntax,
    remaining: u32,
}

impl Reader<'_> {
    fn next(&mut self) -> Result<DataElementHeader, String> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or("Too many DICOM elements")?;
        if self.at > HEADER_LIMIT {
            return Err("Oversized DICOM header".into());
        }
        let mut bytes = [0; 12];
        let n = self
            .file
            .read_at(&mut bytes, self.at)
            .map_err(|e| e.to_string())?;
        let (header, used) = self.syntax.element(&bytes[..n])?;
        self.at += used as u64;
        Ok(header)
    }

    fn value(&mut self, length: u32) -> Result<Vec<u8>, String> {
        if length > 65536 {
            return Err("Oversized DICOM image attribute".into());
        }
        let mut data = vec![0; length as usize];
        self.file
            .read_exact_at(&mut data, self.at)
            .map_err(|e| e.to_string())?;
        self.at += u64::from(length);
        Ok(data)
    }

    fn skip(&mut self, h: DataElementHeader, depth: usize) -> Result<(), String> {
        if h.len.0 != u32::MAX {
            self.at += u64::from(h.len.0);
            return Ok(());
        }
        if depth >= 16 {
            return Err("Deeply nested DICOM sequence".into());
        }
        let end = if h.tag == ITEM {
            END_ITEM
        } else {
            END_SEQUENCE
        };
        loop {
            let child = self.next()?;
            if child.tag == end && child.len.0 == 0 {
                return Ok(());
            }
            self.skip(child, depth + 1)?;
        }
    }

    fn metadata(&mut self) -> Result<Syntax, String> {
        let mut syntax = None;
        loop {
            let mut head = [0; 8];
            self.file
                .read_exact_at(&mut head, self.at)
                .map_err(|e| e.to_string())?;
            if !head.starts_with(&[2, 0]) {
                let transfer = syntax.unwrap_or_else(|| guess(head));
                // Some older writers encapsulate JPEG pixels correctly but
                // encode the dataset attributes as implicit little endian.
                self.syntax = if matches!(transfer, Syntax::Jpeg | Syntax::Rle)
                    && head.starts_with(&[8, 0])
                    && guess(head) == Syntax::Implicit
                {
                    Syntax::Implicit
                } else {
                    transfer
                };
                return Ok(transfer);
            }
            let header = self.next()?;
            if header.tag == tags::TRANSFER_SYNTAX_UID {
                let uid = self.value(header.len.0)?;
                let uid = std::str::from_utf8(&uid).map_err(|_| "Non-ASCII transfer syntax")?;
                syntax = Some(Syntax::transfer(uid.trim_matches(['\0', ' ']))?);
            } else {
                self.skip(header, 0)?;
            }
        }
    }
}

fn guess(first: [u8; 8]) -> Syntax {
    if !first[4..6].iter().all(u8::is_ascii_uppercase) {
        Syntax::Implicit
    } else if first[0] == 0 && first[1] != 0 {
        Syntax::Big
    } else {
        Syntax::Little
    }
}

pub(super) fn read(file: &File, columns: &[super::DicomColumn]) -> Result<Attributes, String> {
    let mut prefix = [0; 4];
    let marker = file.read_exact_at(&mut prefix, 128).is_ok() && prefix == *b"DICM";
    let mut reader = Reader {
        file,
        at: if marker { 132 } else { 0 },
        syntax: Syntax::Little,
        remaining: 8192,
    };
    let syntax = reader.metadata()?;
    let mut fields = BTreeMap::new();
    loop {
        let h = reader.next()?;
        if matches!(
            h.tag,
            tags::PIXEL_DATA | tags::FLOAT_PIXEL_DATA | tags::DOUBLE_FLOAT_PIXEL_DATA
        ) {
            return Ok(Attributes {
                syntax,
                offset: reader.at,
                length: h.len.0,
                pixel_tag: h.tag,
                pixel_vr: h.vr,
                fields,
            });
        }
        if (KEEP.contains(&h.tag) || columns.iter().any(|c| c.0 == h.tag))
            && (h.len.0 <= 512 || h.tag == tags::GRID_FRAME_OFFSET_VECTOR)
        {
            let v = reader.value(h.len.0)?;
            if fields.insert(h.tag, v).is_some() {
                return Err("Duplicate DICOM image attribute".into());
            }
        } else {
            reader.skip(h, 0)?;
        }
    }
}
