use super::{Field, attributes, clean};
use hdf5_reader::{
    Attribute, ByteOrder, Dataset, Datatype, Hdf5File, SliceInfo,
    group::Group,
    messages::{HdfMessage, dataspace::DataspaceType, link::LinkTarget},
};
use std::collections::HashSet;

pub(super) type Catalog = (&'static str, String, Vec<Field>);

pub(super) fn catalog(file: &Hdf5File, bytes: &[u8], matlab: bool) -> Option<Catalog> {
    let root = file.root_group().ok()?;
    let mut info = attrs(file, root.address(), root.attributes().ok()?)?;
    let title = if matlab {
        if !bytes.starts_with(b"MATLAB 7.3") {
            return None;
        }
        let header = clean(std::str::from_utf8(bytes.get(..116)?).ok()?, 128);
        let endian = match bytes.get(126..128)? {
            b"IM" => "little",
            b"MI" => "big",
            _ => return None,
        };
        info = format!("{header} · {endian} endian\n{info}");
        "MATLAB 7.3"
    } else {
        "HDF5"
    };
    let items = fields(file, root, matlab)?;
    Some((title, clean(&info, 8192), items))
}

fn fields(file: &Hdf5File, root: Group, matlab: bool) -> Option<Vec<Field>> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![(String::new(), root)];
    while let Some((prefix, group)) = stack.pop() {
        // A shared object or link needs h5py's exact visitation order.
        if !seen.insert(group.address()) || prefix.len() > 500 || prefix.matches('/').count() > 32 {
            return None;
        }
        plain_object(file, group.address())?;
        let (children, datasets) = group.members().ok()?;
        if children.len() + datasets.len() + seen.len() + stack.len() > 512 {
            return None;
        }
        for child in children {
            stack.push((format!("{prefix}{}/", child.name()), child));
        }
        for source in datasets {
            if !seen.insert(source.address()) {
                return None;
            }
            let name = format!("{prefix}{}", source.name());
            items.push(field(file, name, source, matlab)?);
        }
    }
    // HDF5 iterates component-wise, e.g. a/z sorts before a-1.
    items.sort_by(|a, b| a.name.split('/').cmp(b.name.split('/')));
    Some(items)
}

fn plain_object(file: &Hdf5File, address: u64) -> Option<()> {
    let header = file.get_or_parse_header(address).ok()?;
    for message in &header.messages {
        match message {
            HdfMessage::ExternalFiles(_) => return None,
            HdfMessage::Dataspace(space) if space.dataspace_type == DataspaceType::Null => {
                return None;
            }
            HdfMessage::Link(link) if !matches!(link.target, LinkTarget::Hard { .. }) => {
                return None;
            }
            _ => (),
        }
    }
    Some(())
}

fn attr_value(attr: &Attribute) -> Option<String> {
    if attr.name == "DIMENSION_LABELS" {
        let values = attr.decoded_strings.as_ref()?;
        if values.len() > 32 {
            return None;
        }
        let labels = values.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>();
        return Some(format!("[{}]", labels.join(" ")));
    }
    if !attr.shape.is_empty() {
        return None;
    }
    match attr.datatype {
        Datatype::FloatingPoint { size: 4, .. } => {
            Some(format!("{:?}", attr.read_scalar::<f32>().ok()?))
        }
        Datatype::FloatingPoint { size: 8, .. } => {
            Some(format!("{:?}", attr.read_scalar::<f64>().ok()?))
        }
        Datatype::FixedPoint {
            size: 8,
            signed: true,
            ..
        } => Some(attr.read_scalar::<i64>().ok()?.to_string()),
        Datatype::FixedPoint {
            size: 8,
            signed: false,
            ..
        } => Some(attr.read_scalar::<u64>().ok()?.to_string()),
        Datatype::FixedPoint { .. } => Some(attr.read_as_f64().ok()?.to_string()),
        _ => attr.read_string().ok(),
    }
}

fn attrs(file: &Hdf5File, address: u64, mut attrs: Vec<Attribute>) -> Option<String> {
    if attrs.len() > 24 {
        return None;
    }
    // Dense stores may return creation-indexed attributes in a different
    // order. Keep h5py's ordering when the writer explicitly requested it.
    if attrs.len() > 1
        && file
            .get_or_parse_header(address)
            .ok()?
            .messages
            .iter()
            .any(|m| matches!(m,HdfMessage::AttributeInfo(info) if info.creation_order_tracked))
    {
        return None;
    }
    attrs.sort_by(|a, b| a.name.cmp(&b.name));
    let fields = attrs
        .iter()
        .map(|a| Some((a.name.clone(), attr_value(a)?)))
        .collect::<Option<Vec<_>>>()?;
    Some(attributes(&fields))
}

/// Only read metadata from the pinned file. Do not resolve filter plugins
/// or inflate chunks to determine their storage method.
pub(super) fn compression(file: &Hdf5File, source: &Dataset) -> Option<String> {
    use hdf5_reader::messages::filter_pipeline::{
        FILTER_DEFLATE, FILTER_FLETCHER32, FILTER_SHUFFLE, FILTER_SZIP,
    };
    let header = file.get_or_parse_header(source.address()).ok()?;
    let mut names = Vec::new();
    for message in &header.messages {
        if let HdfMessage::FilterPipeline(p) = message {
            for filter in &p.filters {
                names.push(match filter.id {
                    FILTER_DEFLATE => "Gzip".into(),
                    FILTER_SZIP => "Szip".into(),
                    32000 => "LZF".into(),
                    FILTER_SHUFFLE | FILTER_FLETCHER32 => continue,
                    id => filter
                        .name
                        .as_deref()
                        .filter(|name| !name.is_empty())
                        .map_or_else(|| format!("Filter {id}"), |name| clean(name, 64)),
                });
            }
        }
    }
    Some(if names.is_empty() {
        "None".into()
    } else {
        names.join(", ")
    })
}

pub(super) fn coverage(file: &Hdf5File, first: &mut Field) {
    let Ok(root) = file.root_group() else {
        return;
    };
    let Ok(global) = root.attributes() else {
        return;
    };
    for a in global.iter().chain(first.source.attributes().iter()) {
        if matches!(
            a.name.as_str(),
            "time_coverage_start"
                | "time_coverage_end"
                | "geospatial_lat_min"
                | "geospatial_lat_max"
                | "geospatial_lon_min"
                | "geospatial_lon_max"
        ) && let Some(value) = attr_value(a)
        {
            first.coverage.insert(a.name.clone(), clean(&value, 256));
        }
    }
}

fn labels(raw: &[Attribute], rank: usize, matlab: bool) -> Option<Vec<String>> {
    let mut axes = raw
        .iter()
        .find(|a| a.name == "DIMENSION_LABELS")
        .and_then(|a| a.decoded_strings.clone())
        .unwrap_or_else(|| vec![String::new(); rank]);
    if axes.len() != rank {
        return None;
    }
    if matlab {
        axes.reverse();
    }
    for (i, a) in axes.iter_mut().enumerate() {
        *a = if a.is_empty() {
            format!("dim {i}")
        } else {
            clean(a, 48)
        };
    }
    Some(axes)
}

fn field(file: &Hdf5File, name: String, source: Dataset, matlab: bool) -> Option<Field> {
    if name.starts_with("#refs#/") || name.len() > 500 {
        return None;
    }
    let mut shape = source.shape().to_vec();
    if matlab {
        shape.reverse();
    }
    let dtype = numeric(file, &source)?;
    let raw = source.attributes();
    let axes = labels(&raw, shape.len(), matlab)?;
    let mut fill = None;
    let mut units = String::new();
    for attr in &raw {
        match attr.name.as_str() {
            "_FillValue" => fill = Some(attr.read_as_f64().ok()?),
            "units" => units = clean(&attr_value(attr)?, 128),
            _ => (),
        }
    }
    if matches!(dtype, "int64" | "uint64") && fill.is_some_and(|v| v.abs() >= (1u64 << 53) as f64) {
        return None;
    }
    let detail = clean(&attrs(file, source.address(), raw)?, 4096);
    Some(Field {
        name,
        shape,
        axes,
        dtype,
        units,
        coverage: Default::default(),
        compression: compression(file, &source)?,
        numeric: true,
        detail,
        source,
        fill,
    })
}

pub(super) fn numeric(file: &Hdf5File, source: &Dataset) -> Option<&'static str> {
    plain_object(file, source.address())?;
    if source.ndim() > 32 || source.shape().iter().any(|n| *n == 0 || *n > 1 << 53) {
        return None;
    }
    use ByteOrder::LittleEndian;
    match source.dtype() {
        Datatype::FixedPoint {
            size,
            signed,
            byte_order: LittleEndian,
        } => {
            let types = if *signed {
                ["int8", "int16", "int32", "int64"]
            } else {
                ["uint8", "uint16", "uint32", "uint64"]
            };
            size.is_power_of_two().then_some(())?;
            types.get(size.trailing_zeros() as usize).copied()
        }
        Datatype::FloatingPoint {
            size: 4,
            byte_order: LittleEndian,
        } => Some("float32"),
        Datatype::FloatingPoint {
            size: 8,
            byte_order: LittleEndian,
        } => Some("float64"),
        _ => None,
    }
}

pub(super) fn sample(source: &Dataset, dtype: &str, selection: &SliceInfo) -> Option<Vec<f64>> {
    // Read the actual element type before conversion. A same-width reinterpretation
    // (e.g. i32 as f32) would silently change both the plot and the histogram.
    macro_rules! values {
        ($t:ty) => {
            source
                .read_slice::<$t>(selection)
                .ok()?
                .iter()
                .map(|v| *v as f64)
                .collect()
        };
    }
    Some(match dtype {
        "int8" => values!(i8),
        "uint8" => values!(u8),
        "int16" => values!(i16),
        "uint16" => values!(u16),
        "int32" => values!(i32),
        "uint32" => values!(u32),
        "int64" => values!(i64),
        "uint64" => values!(u64),
        "float32" => values!(f32),
        "float64" => values!(f64),
        _ => return None,
    })
}
