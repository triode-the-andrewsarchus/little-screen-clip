//! APK manifests may contain plain XML or Android's chunked binary XML.
//! Read only the string pool and start elements, never load resource references.
use super::{Contents, Package, Result};
use crate::inspection::{field_at as number, le16_at as word, le32_at as uint};

pub(super) fn read(data: &mut Contents, package: &mut Package) -> Result<Vec<String>> {
    let bytes = data.member("AndroidManifest.xml")?;
    if bytes.starts_with(&[3, 0]) {
        binary(&bytes, package)?;
    } else {
        let text = super::xml_text(&bytes)?;
        let doc = crate::xml(text.as_bytes())?;
        for (i, element) in doc
            .descendants()
            .filter(roxmltree::Node::is_element)
            .enumerate()
        {
            let attributes = element
                .attributes()
                .map(|a| (a.name(), a.value()))
                .collect::<Vec<_>>();
            record(package, i == 0, element.tag_name().name(), &attributes)?;
        }
    }
    // Resource IDs can point to adaptive icons. These names are candidates only.
    let mut paths: Vec<_> = data
        .names
        .keys()
        .filter(|s| {
            let stem = s.rsplit('/').next().unwrap_or_default().split('.').next();
            (s.starts_with("res/mipmap") || s.starts_with("res/drawable"))
                && matches!(
                    stem,
                    Some("ic_launcher" | "icon" | "app_icon" | "ic_launcher_round")
                )
        })
        .cloned()
        .collect();
    paths.sort_by_cached_key(|s| {
        (
            s.contains("round"),
            std::cmp::Reverse(s.matches('x').count()),
        )
    });
    Ok(paths)
}

fn record(package: &mut Package, first: bool, tag: &str, attrs: &[(&str, &str)]) -> Result<()> {
    let value = |key| {
        attrs
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, v)| *v)
            .unwrap_or_default()
    };
    if first {
        if tag != "manifest" {
            return Err("Missing Android manifest".into());
        }
        package.field("Name", value("package"));
        for key in ["versionCode", "versionName", "compileSdkVersion"] {
            package.field(key, value(key));
        }
    } else if matches!(tag, "uses-sdk" | "application") {
        for (name, text) in attrs {
            package.field(name, text);
        }
    } else if matches!(tag, "uses-library" | "uses-native-library")
        && value("required").eq_ignore_ascii_case("false")
    {
        package.field("Optional library", value("name"));
    } else if tag.starts_with("uses-")
        || matches!(
            tag,
            "permission" | "service" | "activity" | "receiver" | "provider"
        )
    {
        package.field(tag, value("name"));
    }
    Ok(())
}

// Both the outer XML container and its children begin with ResChunk_header.
// Keep each declared extent inside the enclosing chunk before indexing fields.
fn chunk(data: &[u8]) -> Result<(&[u8], usize)> {
    let header = word(data, 2)?;
    let size = uint(data, 4)? as usize;
    let block = data
        .get(..size)
        .filter(|_| (8..=size).contains(&header))
        .ok_or("Invalid Android XML block")?;
    Ok((block, header))
}

fn binary(bytes: &[u8], package: &mut Package) -> Result<()> {
    let (root, header) = chunk(bytes)?;
    let mut chunks = &root[header..];
    // Resource maps and namespace declarations can precede the manifest, but
    // start elements are invalid until the first string pool has been read.
    let mut strings = None;
    let mut first = true;
    let mut budget = 8 << 20;
    for _ in 0..65536 {
        if chunks.is_empty() {
            return if first {
                Err("Missing Android manifest".into())
            } else {
                Ok(())
            };
        }
        let (block, header) = chunk(chunks)?;
        chunks = &chunks[block.len()..];
        match word(block, 0)? {
            1 if strings.is_none() => strings = Some(StringPool::new(block, header)?),
            1 => return Err("Duplicate Android string pool".into()),
            0x102 => {
                // Repeated indices share a decoded byte budget across elements.
                let pool = strings.as_ref().ok_or("Missing Android string pool")?;
                pool.element(&block[header..], &mut budget, package, first)?;
                first = false;
            }
            _ => {}
        }
    }
    Err("Too many Android XML blocks".into())
}

struct StringPool<'a> {
    index: &'a [u8],
    data: &'a [u8],
    utf8: bool,
}

impl<'a> StringPool<'a> {
    fn new(block: &'a [u8], header: usize) -> Result<Self> {
        let count = uint(block, 8)? as usize;
        let start = uint(block, 20)? as usize;
        if header < 28 || count > 65536 || header + 4 * count > start || start > block.len() {
            return Err("Invalid Android string index".into());
        }
        Ok(Self {
            index: &block[header..header + 4 * count],
            data: &block[start..],
            utf8: uint(block, 16)? & 256 != 0,
        })
    }

    fn string(&self, index: u32, budget: &mut usize) -> Result<String> {
        let offset = (index as usize)
            .checked_mul(4)
            .ok_or("Invalid Android index")?;
        let start = uint(self.index, offset)? as usize;
        let mut data = self
            .data
            .get(start..)
            .ok_or("Invalid Android string offset")?;
        let units = length(&mut data, self.utf8)?;
        let (bytes, encoding) = if self.utf8 {
            (length(&mut data, true)?, encoding_rs::UTF_8)
        } else {
            (
                units.checked_mul(2).ok_or("Android string too long")?,
                encoding_rs::UTF_16LE,
            )
        };
        let bytes = data.get(..bytes).ok_or("Truncated Android string")?;
        let sample = &bytes[..bytes.len().min(if self.utf8 { 4096 } else { 8192 })];
        *budget = budget
            .checked_sub(sample.len())
            .ok_or("Android manifest exceeds expansion limit")?;
        Ok(encoding.decode_without_bom_handling(sample).0.into_owned())
    }

    fn attribute(&self, attr: &[u8], budget: &mut usize) -> Result<(String, String)> {
        let mut string = |index| self.string(index, budget);
        let key = string(uint(attr, 4)?)?;
        let raw = uint(attr, 8)?;
        let value = uint(attr, 16)?;
        let text = match (raw, attr[15]) {
            (u32::MAX, 3) => string(value)?,
            (u32::MAX, 1) => format!("@0x{value:08x}"),
            (u32::MAX, 18) => if value == 0 { "False" } else { "True" }.into(),
            (u32::MAX, _) => value.to_string(),
            _ => string(raw)?,
        };
        Ok((key, text))
    }

    fn element(
        &self,
        tag: &[u8],
        budget: &mut usize,
        package: &mut Package,
        first: bool,
    ) -> Result<()> {
        let name = self.string(uint(tag, 4)?, budget)?;
        let start = word(tag, 8)?;
        let stride = word(tag, 10)?;
        let count = word(tag, 12)?;
        if start < 20 || count > 256 || stride < 20 || start + count * stride > tag.len() {
            return Err("Invalid Android attributes".into());
        }
        let mut attrs = Vec::with_capacity(count);
        for attr in tag[start..].chunks_exact(stride).take(count) {
            attrs.push(self.attribute(attr, budget)?);
        }
        let refs: Vec<_> = attrs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        record(package, first, &name, &refs)
    }
}

// UTF-8 strings carry both a UTF-16 unit count and a byte count. UTF-16
// strings have one unit count. A high bit extends either length by one unit.
fn length(input: &mut &[u8], utf8: bool) -> Result<usize> {
    let width = if utf8 { 1 } else { 2 };
    let mut unit = || {
        let n = if utf8 {
            number::<1>(input, 0)?[0] as usize
        } else {
            word(input, 0)?
        };
        *input = &input[width..];
        Ok::<_, String>(n)
    };
    let high = 1 << (width * 8 - 1);
    let first = unit()?;
    if first < high {
        Ok(first)
    } else {
        Ok(((first - high) << (width * 8)) | unit()?)
    }
}
