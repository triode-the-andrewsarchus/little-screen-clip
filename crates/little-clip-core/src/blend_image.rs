//! Bounded Blender thumbnails and input validation for the isolated scene importer.
mod subdivision;
use crate::{ImageThumbnail, file_source::FileSource};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
pub use subdivision::subdivision_levels;

const SCAN_LIMIT: usize = 8 * 1024 * 1024;
const EDGE_LIMIT: u32 = 1024;

struct PreviewRead<'a, R> {
    inner: R,
    cancelled: &'a AtomicBool,
    deadline: Instant,
    remaining: usize,
}
impl<'a, R> PreviewRead<'a, R> {
    fn new(inner: R, cancelled: &'a AtomicBool, deadline: Instant) -> Self {
        Self {
            inner,
            cancelled,
            deadline,
            remaining: SCAN_LIMIT,
        }
    }
}
impl<R: Read> Read for PreviewRead<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::other("Blend preview cancelled"));
        }
        if Instant::now() >= self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Blend preview timed out",
            ));
        }
        if self.remaining == 0 {
            return Err(io::Error::other(
                "Blend preview exceeds the prefix scan limit",
            ));
        }
        let count = buffer.len().min(self.remaining).min(32 * 1024);
        let read = self.inner.read(&mut buffer[..count])?;
        self.remaining -= read;
        Ok(read)
    }
}

/// Extracts the saved scene thumbnail through an ordinary, identity-checked file.
///
/// Supports legacy 32/64-bit and Blender 5 headers, gzip and Zstandard streams.
/// Only the preview prefix is read: scene structures, scripts and external
/// resources are never loaded. Compressed and decoded reads each have an 8 MiB
/// budget. Cancellation and the shared eight-second deadline are cooperative
/// between reads and cannot interrupt a filesystem read already in flight.
///
/// # Errors
/// Returns guarded-source, cancellation, budget, compression, malformed-header
/// or absent-thumbnail errors. A scene without a saved preview is not rendered.
pub fn thumbnail(path: &Path, cancelled: &AtomicBool) -> Result<ImageThumbnail, String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("Blend preview cancelled".into());
    }
    let input = crate::kernel_interface::open_content(path, true).map_err(|e| e.to_string())?;
    thumbnail_input(&input, cancelled)
}

/// Read only the saved preview from the start of a pinned Blender project.
/// A caller reusing this handle must rewind it before importing the scene.
///
/// # Errors
/// Rejects protected, stale, cancelled, malformed and coverless sources.
pub fn thumbnail_input(input: &File, cancelled: &AtomicBool) -> Result<ImageThumbnail, String> {
    let source = FileSource::capture_file(input)?;
    let result = load(input, cancelled).map_err(|e| e.to_string())?;
    let thumbnail = ImageThumbnail::from_rgba(if result.width().max(result.height()) > 512 {
        image::DynamicImage::ImageRgba8(result)
            .thumbnail(512, 512)
            .into_rgba8()
    } else {
        result
    });
    if cancelled.load(Ordering::Relaxed) {
        return Err("Blend preview cancelled".into());
    }
    source.check_file(input)?;
    Ok(thumbnail)
}

fn load(input: &File, cancelled: &AtomicBool) -> io::Result<image::RgbaImage> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let input = BufReader::new(PreviewRead::new(input, cancelled, deadline));
    preview(&mut PreviewRead::new(decoder(input)?, cancelled, deadline))
}

fn decoder<'a>(mut input: impl BufRead + 'a) -> io::Result<Box<dyn Read + 'a>> {
    let compression = {
        let signature = input.fill_buf()?;
        if signature.starts_with(&[0x1f, 0x8b]) {
            1
        } else if signature.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
            2
        } else {
            0
        }
    };
    Ok(match compression {
        1 => Box::new(flate2::read::MultiGzDecoder::new(input)),
        2 => {
            let mut decoder = zstd::stream::read::Decoder::with_buffer(input)?;
            decoder.window_log_max(25)?;
            Box::new(decoder)
        }
        _ => Box::new(input),
    })
}

// Expanded bytes have their own quota. A tiny compressed project must not
// bypass the mesh importer's input cap. No scene blocks are interpreted here.
pub(crate) fn scene_input(
    bytes: Vec<u8>,
    limit: usize,
    cancelled: &AtomicBool,
) -> io::Result<Vec<u8>> {
    if cancelled.load(Ordering::Relaxed) || bytes.len() > limit {
        return Err(invalid("Blender import cancelled or over budget"));
    }
    let data = if bytes.starts_with(b"BLENDER") {
        bytes
    } else {
        let mut read = PreviewRead {
            inner: decoder(bytes.as_slice())?,
            cancelled,
            deadline: Instant::now() + Duration::from_secs(8),
            remaining: limit.saturating_add(1),
        };
        let mut expanded = Vec::new();
        read.read_to_end(&mut expanded)?;
        expanded
    };
    header(&mut data.as_slice())?;
    Ok(data)
}

fn array<const N: usize>(reader: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn number(bytes: [u8; 4], little: bool) -> u32 {
    if little {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    }
}
fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

struct Header {
    version: u32,
    block_size: usize,
    little: bool,
    modern: bool,
}
fn header(reader: &mut impl Read) -> io::Result<Header> {
    let header = array::<12>(reader)?;
    if &header[..7] != b"BLENDER" {
        return Err(invalid("Not a Blend file"));
    }
    let modern = &header[7..9] == b"17";
    let (block_size, little, version) = if modern {
        let tail = array::<5>(reader)?;
        if &header[9..12] != b"-01" || tail[0] != b'v' || !tail[1..].iter().all(u8::is_ascii_digit)
        {
            return Err(invalid("Unsupported Blend file header"));
        }
        (32, true, version_digits(&tail[1..]))
    } else {
        let block_size = match header[7] {
            b'_' => 20,
            b'-' => 24,
            _ => return Err(invalid("Invalid Blend pointer-size marker")),
        };
        if !matches!(header[8], b'v' | b'V') || !header[9..].iter().all(u8::is_ascii_digit) {
            return Err(invalid("Invalid Blend endian/version marker"));
        }
        (block_size, header[8] == b'v', version_digits(&header[9..]))
    };
    Ok(Header {
        version,
        block_size,
        little,
        modern,
    })
}

fn version_digits(digits: &[u8]) -> u32 {
    digits.iter().fold(0, |v, d| v * 10 + u32::from(d - b'0'))
}

impl Header {
    fn block(&self, reader: &mut impl Read) -> io::Result<([u8; 4], u64, u32)> {
        let mut block = [0_u8; 32];
        reader.read_exact(&mut block[..self.block_size])?;
        let length = if self.modern {
            let mut bytes = [0; 8];
            bytes.copy_from_slice(&block[16..24]);
            u64::from_le_bytes(bytes)
        } else {
            u64::from(number(
                [block[4], block[5], block[6], block[7]],
                self.little,
            ))
        };

        let i = if self.modern { 4 } else { self.block_size - 8 };
        let schema = number(block[i..i + 4].try_into().unwrap(), self.little);
        Ok((block[..4].try_into().unwrap(), length, schema))
    }
}

/// Count datablock headers when the complete directory fits in the preview budget.
/// Linked resources, pointer values, meshes and scripts are never interpreted.
pub(crate) fn inventory(
    file: &File,
    cancel: &AtomicBool,
    out: &mut crate::model3d::Inventory,
) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let compressed = BufReader::new(PreviewRead::new(file, cancel, deadline));
    let mut stream = PreviewRead::new(decoder(compressed)?, cancel, deadline);
    let h = header(&mut stream)?;
    out.version = format!("{}.{:02}", h.version / 100, h.version % 100);
    let (mut objects, mut materials) = (0u64, 0u64);
    for _ in 0..65_536 {
        if stream.remaining < h.block_size {
            return Ok(());
        }
        let (id, length, _) = match h.block(&mut stream) {
            Ok(block) => block,
            // A detached thumbnail may end here. The version is reliable,
            // but object totals require a full directory terminated by ENDB.
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        if length > stream.remaining as u64 {
            return Ok(());
        }
        match &id {
            b"ENDB" => {
                out.objects = Some(objects);
                out.materials = Some(materials);
                return Ok(());
            }
            b"OB\0\0" => objects += 1,
            b"MA\0\0" => materials += 1,
            _ => {}
        }
        if std::io::copy(&mut (&mut stream).take(length), &mut io::sink())? != length {
            return Err(invalid("Short Blend block"));
        }
    }
    Ok(())
}

fn preview(reader: &mut impl Read) -> io::Result<image::RgbaImage> {
    let header = header(reader)?;
    let little = header.little;
    // Scene previews precede GLOB/DNA/scene data. Do not scan those structures.
    for _ in 0..1024 {
        let (block, length, _) = header.block(reader)?;
        if length > SCAN_LIMIT as u64 {
            return Err(invalid("Blend preview block exceeds its size limit"));
        }
        match &block {
            b"REND" => {
                let mut left = length as usize;
                let mut skipped = [0_u8; 4096];
                while left != 0 {
                    let count = left.min(skipped.len());
                    reader.read_exact(&mut skipped[..count])?;
                    left -= count;
                }
            }
            b"TEST" => return pixels(reader, length, little),
            _ => return Err(invalid("Blend file has no saved scene preview")),
        }
    }
    Err(invalid("Blend preview exceeds its block-count limit"))
}

fn pixels(reader: &mut impl Read, length: u64, little: bool) -> io::Result<image::RgbaImage> {
    if length < 8 {
        return Err(invalid("Truncated Blend preview dimensions"));
    }
    let size = array::<8>(reader)?;
    let width = number([size[0], size[1], size[2], size[3]], little);
    let height = number([size[4], size[5], size[6], size[7]], little);
    if width == 0 || height == 0 || width > EDGE_LIMIT || height > EDGE_LIMIT {
        return Err(invalid("Blend preview dimensions exceed their limit"));
    }
    let bytes = width as usize * height as usize * 4;
    if length != bytes as u64 + 8 {
        return Err(invalid("Invalid Blend preview payload length"));
    }
    let mut pixels = vec![0; bytes];
    reader.read_exact(&mut pixels)?;
    let mut image = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| invalid("Invalid Blend preview pixels"))?;
    // Embedded image rows use a bottom-left origin; desktop previews use top-left.
    image::imageops::flip_vertical_in_place(&mut image);
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn block(
        bytes: &mut Vec<u8>,
        code: &[u8; 4],
        payload: &[u8],
        pointer: usize,
        little: bool,
        modern: bool,
    ) {
        let mut header = vec![0; if modern { 32 } else { 16 + pointer }];
        header[..4].copy_from_slice(code);
        if modern {
            header[16..24].copy_from_slice(&(payload.len() as u64).to_le_bytes());
        } else {
            let length = payload.len() as u32;
            header[4..8].copy_from_slice(&if little {
                length.to_le_bytes()
            } else {
                length.to_be_bytes()
            });
        }
        bytes.extend(header);
        bytes.extend_from_slice(payload);
    }

    #[test]
    fn subdivision_uses_saved_offsets_and_separate_maxima() {
        let mut bytes = b"BLENDER17-01v0503".to_vec();
        let names = [b"modifier".as_slice(), b"renderLevels", b"levels"];
        let types = [b"SubsurfModifierData".as_slice(), b"ModifierData", b"short"];
        let mut dna = b"SDNA".to_vec();
        for (tag, items) in [(b"NAME", names), (b"TYPE", types)] {
            dna.extend(tag);
            dna.extend((items.len() as u32).to_le_bytes());
            for text in items {
                dna.extend(text);
                dna.push(0)
            }
            dna.resize(dna.len().next_multiple_of(4), 0);
        }
        dna.extend(b"TLEN");
        dna.extend([8, 0, 4, 0, 2, 0, 0, 0]);
        dna.extend(b"STRC");
        dna.extend(1u32.to_le_bytes());
        for word in [0u16, 3, 1, 0, 2, 1, 2, 2] {
            dna.extend(word.to_le_bytes())
        }
        for (levels, render) in [(3u16, 2u16), (1, 5)] {
            let mut data = vec![0; 4];
            data.extend(render.to_le_bytes());
            data.extend(levels.to_le_bytes());
            block(&mut bytes, b"DATA", &data, 8, true, true);
        }
        block(&mut bytes, b"DNA1", &dna, 8, true, true);
        block(&mut bytes, b"ENDB", &[], 8, true, true);
        let read = |b: &[u8]| subdivision::read(b, &false.into());
        assert_eq!(read(&bytes), Some([3, 5]));
        assert_eq!(read(&bytes[..bytes.len() - 1]), None);
        let n = bytes.windows(4).position(|w| w == b"NAME").unwrap();
        bytes[n + 4..n + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&bytes), None);
    }

    #[test]
    #[ignore = "Requires BLEND_SUBDIVISION_FILE with one viewport 3, render 4 modifier"]
    fn saved_subdivision_file() {
        let path = std::env::var_os("BLEND_SUBDIVISION_FILE").unwrap();
        let mut file = File::open(path).unwrap();
        assert_eq!(subdivision_levels(&mut file, &false.into()), Some([3, 4]));
    }

    fn fixture(pointer: usize, little: bool, modern: bool) -> Vec<u8> {
        let mut bytes = if modern {
            b"BLENDER17-01v0500".to_vec()
        } else {
            let mut header = b"BLENDER_v276".to_vec();
            header[7] = if pointer == 4 { b'_' } else { b'-' };
            header[8] = if little { b'v' } else { b'V' };
            header
        };
        block(&mut bytes, b"REND", &[0; 4], pointer, little, modern);
        let mut data = Vec::new();
        for dimension in [2_u32, 2] {
            data.extend_from_slice(&if little {
                dimension.to_le_bytes()
            } else {
                dimension.to_be_bytes()
            });
        }
        // Bottom row is blue/yellow, top row red/green. Stored bottom to top.
        data.extend_from_slice(&[
            0, 0, 255, 255, 255, 255, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255,
        ]);
        block(&mut bytes, b"TEST", &data, pointer, little, modern);
        bytes
    }
    #[test]
    fn detached_blend_preview_keeps_version_without_inventing_zero_objects() {
        use std::io::Seek;
        let mut file = tempfile::tempfile().unwrap();
        let mut data = fixture(8, true, false);
        let mut out = crate::model3d::Inventory::default();
        file.write_all(&data).unwrap();
        file.rewind().unwrap();
        inventory(&file, &false.into(), &mut out).unwrap();
        assert_eq!(out.version, "2.76");
        assert_eq!(out.objects, None);
        file.rewind().unwrap();
        block(&mut data, b"OB\0\0", &[0; 4], 8, true, false);
        block(&mut data, b"ENDB", &[], 8, true, false);
        file.write_all(&data).unwrap();
        file.rewind().unwrap();
        inventory(&file, &false.into(), &mut out).unwrap();
        assert_eq!(out.objects, Some(1));
    }

    #[test]
    fn legacy_and_modern_thumbnails_preserve_colors_and_top_left_row_order() {
        for (pointer, little, modern) in [
            (4, true, false),
            (8, true, false),
            (4, false, false),
            (8, false, false),
            (8, true, true),
        ] {
            let image = preview(&mut Cursor::new(fixture(pointer, little, modern))).unwrap();
            assert_eq!(image.dimensions(), (2, 2));
            assert_eq!(
                image.as_raw(),
                &[
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255
                ]
            );
        }
    }
    #[test]
    fn plain_gzip_and_zstd_prefixes_use_the_same_guarded_reader() {
        let bytes = fixture(8, true, true);
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzip.write_all(&bytes).unwrap();
        let gzip = gzip.finish().unwrap();
        let zstd = zstd::stream::encode_all(bytes.as_slice(), 1).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.blend");
        for content in [&bytes, &gzip, &zstd] {
            assert_eq!(
                scene_input(content.clone(), 4096, &false.into()).unwrap(),
                bytes
            );
            assert!(scene_input(content.clone(), 4096, &true.into()).is_err());
            std::fs::write(&path, content).unwrap();
            let result = thumbnail(&path, &AtomicBool::new(false)).unwrap();
            assert_eq!((result.width, result.height), (2, 2));
            assert_eq!(&result.premultiplied_rgba[..4], &[255, 0, 0, 255]);
        }
        std::fs::write(&path, bytes).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len((SCAN_LIMIT * 4) as u64)
            .unwrap();
        assert!(
            thumbnail(&path, &AtomicBool::new(false)).is_ok(),
            "scene size must not force full-file loading"
        );
        assert!(
            thumbnail(&path, &AtomicBool::new(true))
                .unwrap_err()
                .contains("cancelled")
        );
    }
    #[test]
    fn malformed_lengths_dimensions_and_missing_previews_fail_without_allocating_a_scene() {
        let bytes = fixture(4, true, false);
        for size in 0..bytes.len() {
            assert!(
                preview(&mut Cursor::new(&bytes[..size])).is_err(),
                "accepted truncated prefix {size}"
            );
        }
        let test = bytes.windows(4).position(|word| word == b"TEST").unwrap();
        for (offset, value) in [(4, u32::MAX), (20, 0), (20, 1025), (24, 0)] {
            let mut invalid = bytes.clone();
            invalid[test + offset..test + offset + 4].copy_from_slice(&value.to_le_bytes());
            assert!(preview(&mut Cursor::new(invalid)).is_err());
        }
        let mut missing = b"BLENDER_v276".to_vec();
        block(&mut missing, b"GLOB", &[], 4, true, false);
        assert!(
            preview(&mut Cursor::new(missing))
                .unwrap_err()
                .to_string()
                .contains("no saved scene preview")
        );
    }
    #[test]
    fn scene_import_requires_a_header_and_bounds_decoded_bytes() {
        let mut data = fixture(4, true, false);
        data.resize(8192, 0);
        let compressed = zstd::stream::encode_all(data.as_slice(), 1).unwrap();
        assert!(compressed.len() < 512);
        assert!(scene_input(compressed, 512, &false.into()).is_err());
        assert!(scene_input(b"BLENDERnot-a-project".to_vec(), 512, &false.into()).is_err());
    }

    #[test]
    fn compressed_prefix_bombs_and_expired_reads_are_bounded() {
        let mut bomb = b"BLENDER_v276".to_vec();
        block(&mut bomb, b"REND", &vec![0; SCAN_LIMIT], 4, true, false);
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzip.write_all(&bomb).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("bomb.blend");
        std::fs::write(&path, gzip.finish().unwrap()).unwrap();
        assert!(
            thumbnail(&path, &AtomicBool::new(false))
                .unwrap_err()
                .contains("scan limit")
        );
        let cancel = AtomicBool::new(false);
        let mut expired = PreviewRead::new(
            Cursor::new(b"x"),
            &cancel,
            Instant::now() - Duration::from_secs(1),
        );
        assert_eq!(
            expired.read(&mut [0; 1]).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }
    #[test]
    #[ignore = "requires BLEND_TEST_FILE and installed blender-thumbnailer for a reference comparison"]
    fn real_scene_matches_installed_thumbnailer_pixels() {
        let path = std::env::var_os("BLEND_TEST_FILE").expect("set BLEND_TEST_FILE");
        let actual = thumbnail(Path::new(&path), &AtomicBool::new(false)).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("reference.png");
        assert!(
            std::process::Command::new("blender-thumbnailer")
                .arg(&path)
                .arg(&output)
                .status()
                .unwrap()
                .success()
        );
        let reference =
            ImageThumbnail::generate(&std::fs::read(output).unwrap(), 512, 512).unwrap();
        assert_eq!(
            (actual.width, actual.height),
            (reference.width, reference.height)
        );
        assert_eq!(actual.premultiplied_rgba, reference.premultiplied_rgba);
    }
}
