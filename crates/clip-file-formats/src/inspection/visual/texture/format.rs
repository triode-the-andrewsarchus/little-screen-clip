use texture2ddecoder::*;

#[derive(Clone, Copy)]
pub(super) enum Format {
    Bytes(&'static str),
    Packed(super::dds::Masks),
    Block(&'static str, usize, fn(&[u8], &mut [u32])),
    Astc(usize, usize),
    Other,
}

use Format::*;

const BC1: Format = Block("BC1", 8, decode_bc1_block);
const BC1A: Format = Block("BC1 alpha", 8, decode_bc1a_block);
const BC2: Format = Block("BC2", 16, decode_bc2_block);
const BC3: Format = Block("BC3", 16, decode_bc3_block);
const BC4: Format = Block("BC4", 8, decode_bc4_block);
const BC5: Format = Block("BC5", 16, decode_bc5_block);
const BC6U: Format = Block("BC6H UF", 16, decode_bc6_block_unsigned);
const BC6S: Format = Block("BC6H SF", 16, decode_bc6_block_signed);
const BC7: Format = Block("BC7", 16, decode_bc7_block);
const ETC2: Format = Block("ETC2 RGB", 8, decode_etc2_rgb_block);
const ETC2A: Format = Block("ETC2 RGBA", 16, decode_etc2_rgba8_block);
const ETC2A1: Format = Block("ETC2 alpha", 8, decode_etc2_rgba1_block);
const ASTC: [(usize, usize); 14] = [
    (4, 4),
    (5, 4),
    (5, 5),
    (6, 5),
    (6, 6),
    (8, 5),
    (8, 6),
    (8, 8),
    (10, 5),
    (10, 6),
    (10, 8),
    (10, 10),
    (12, 10),
    (12, 12),
];

impl Format {
    pub(super) fn name(self) -> String {
        match self {
            Bytes(name) => format!("{name}8"),
            Packed(masks) => masks.name(),
            Block(name, ..) => name.to_owned(),
            Astc(w, h) => format!("ASTC {w}×{h}"),
            Other => "Unsupported pixel encoding".into(),
        }
    }
    pub(super) fn layout(self) -> (usize, usize, usize) {
        match self {
            Bytes(name) => (1, 1, name.len()),
            Packed(masks) => (1, 1, masks.bytes()),
            Block(_, bytes, _) => (4, 4, bytes),
            Astc(w, h) => (w, h, 16),
            Other => (1, 1, 0),
        }
    }

    pub(super) fn decode(self, bytes: &[u8], out: &mut [u32; 144]) {
        match self {
            Block(_, _, decode) => decode(bytes, &mut out[..16]),
            Astc(w, h) => decode_astc_block(bytes, w, h, out),
            Bytes(name) => out[0] = u32::from_le_bytes(pixel(name, bytes)),
            Packed(masks) => out[0] = masks.decode(bytes),
            Other => (),
        }
    }

    pub(super) fn vk(n: u32) -> Self {
        match n {
            9 | 15 => Bytes("R"),
            16 | 22 => Bytes("RG"),
            23 | 29 => Bytes("RGB"),
            30 | 36 => Bytes("BGR"),
            37 | 43 => Bytes("RGBA"),
            44 | 50 => Bytes("BGRA"),
            131..=152 => [
                BC1, BC1, BC1A, BC1A, BC2, BC2, BC3, BC3, BC4, Other, BC5, Other, BC6U, BC6S, BC7,
                BC7, ETC2, ETC2, ETC2A1, ETC2A1, ETC2A, ETC2A,
            ][(n - 131) as usize],
            157..=184 => {
                let (w, h) = ASTC[((n - 157) / 2) as usize];
                Astc(w, h)
            }
            _ => Other,
        }
    }

    pub(super) fn fourcc(code: &[u8; 4]) -> Self {
        match code {
            b"DXT1" => BC1A,
            b"DXT2" | b"DXT3" => BC2,
            b"DXT4" | b"DXT5" => BC3,
            b"ATI1" | b"BC4U" => BC4,
            b"ATI2" | b"BC5U" => BC5,
            _ => Other,
        }
    }

    pub(super) fn dxgi(n: usize) -> Self {
        use super::dds::Masks;
        // Leave typeless, signed-normalized and depth formats as metadata.
        match n {
            24 => Packed(Masks::RGB10A2),
            28 | 29 => Bytes("RGBA"),
            49 => Bytes("RG"),
            61 => Bytes("R"),
            65 => Bytes("A"),
            71 | 72 => BC1A,
            74 | 75 => BC2,
            77 | 78 => BC3,
            80 => BC4,
            83 => BC5,
            85 => Packed(Masks::RGB565),
            86 => Packed(Masks::ARGB1555),
            87 | 91 => Bytes("BGRA"),
            88 | 93 => Bytes("BGRX"),
            95 => BC6U,
            96 => BC6S,
            98 | 99 => BC7,
            115 => Packed(Masks::ARGB4444),
            _ => Other,
        }
    }

    pub(super) fn gl(ty: usize, format: usize, internal: usize) -> Self {
        if ty == 0x1401 {
            return match format {
                0x1903 => Bytes("R"),
                0x8227 => Bytes("RG"),
                0x1906 => Bytes("A"),
                0x1907 => Bytes("RGB"),
                0x1908 => Bytes("RGBA"),
                0x1909 => Bytes("L"),
                0x190A => Bytes("LA"),
                0x80e0 => Bytes("BGR"),
                0x80e1 => Bytes("BGRA"),
                _ => Other,
            };
        }
        if ty != 0 {
            return Other;
        }
        match internal {
            0x83f0..=0x83f3 | 0x8c4c..=0x8c4f => [BC1, BC1A, BC2, BC3][internal & 3],
            0x8dbb => BC4,
            0x8dbd => BC5,
            0x8e8c..=0x8e8f => [BC7, BC7, BC6S, BC6U][internal & 3],
            0x9274..=0x9279 => [ETC2, ETC2A1, ETC2A][(internal - 0x9274) / 2],
            0x93b0..=0x93bd | 0x93d0..=0x93dd => {
                let (w, h) = ASTC[internal & 15];
                Astc(w, h)
            }
            _ => Other,
        }
    }

    pub(super) fn valve(n: usize) -> Self {
        match n {
            0 => Bytes("RGBA"),
            1 => Bytes("ABGR"),
            2 => Bytes("RGB"),
            3 => Bytes("BGR"),
            5 => Bytes("L"),
            6 => Bytes("LA"),
            8 => Bytes("A"),
            11 => Bytes("ARGB"),
            12 => Bytes("BGRA"),
            13 => BC1,
            14 => BC2,
            15 => BC3,
            16 => Bytes("BGRX"),
            20 => BC1A,
            37 => BC5,
            38 => BC4,
            _ => Other,
        }
    }
}

// texture2ddecoder uses packed 0xAARRGGBB integers.
fn pixel(name: &str, b: &[u8]) -> [u8; 4] {
    match name {
        "RGBA" => [b[2], b[1], b[0], b[3]],
        "ABGR" => [b[1], b[2], b[3], b[0]],
        "ARGB" => [b[3], b[2], b[1], b[0]],
        "RGB" => [b[2], b[1], b[0], 255],
        "BGR" | "BGRX" => [b[0], b[1], b[2], 255],
        "BGRA" => [b[0], b[1], b[2], b[3]],
        "L" => [b[0], b[0], b[0], 255],
        "LA" => [b[0], b[0], b[0], b[1]],
        "RG" => [0, b[1], b[0], 255],
        "A" => [255, 255, 255, b[0]],
        _ => [0, 0, b[0], 255],
    }
}
