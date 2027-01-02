//! Use NetCDF's variable order and dimension names rather than exposing
//! implementation datasets and HDF5 dimension scales as extra variables.
use super::{Field, MAX_CHUNK, MAX_HEADER, MAX_READ, attributes, clean, hdf};
use hdf5_reader::Hdf5File;
use netcdf_reader::{
    NcAttrValue, NcAttribute, NcFile, NcFormat, NcOpenOptions, NcType, NcVariable,
};
use std::sync::Arc;

pub(super) fn catalog(file: &Hdf5File, bytes: Arc<[u8]>) -> Option<hdf::Catalog> {
    let options = NcOpenOptions {
        max_chunk_bytes: MAX_CHUNK,
        max_read_bytes: MAX_READ,
        max_object_header_bytes: MAX_HEADER,
        chunk_cache_bytes: 4 << 20,
        ..Default::default()
    };
    let nc = NcFile::from_owner(bytes, options).ok()?;
    let title = match nc.format() {
        NcFormat::Nc4 => "NetCDF · NETCDF4",
        NcFormat::Nc4Classic => "NetCDF · NETCDF4_CLASSIC",
        _ => return None,
    };
    let group = nc.root_group().ok()?;
    if !group.groups.is_empty() || group.variables.len() > 512 || group.dimensions.len() > 512 {
        return None;
    }
    let dimensions = group
        .dimensions
        .iter()
        .map(|d| format!("{} [{}]", d.name, d.size))
        .collect::<Vec<_>>()
        .join(", ");
    let info = clean(
        &format!("Dimensions · {dimensions}\n{}", attrs(&group.attributes)?),
        8192,
    );
    let items = group
        .variables
        .iter()
        .map(|v| field(file, v))
        .collect::<Option<_>>()?;
    Some((title, info, items))
}

// NcAttrValue::as_f64 returns only element zero, even for vector attributes.
fn scalar(value: &NcAttrValue) -> Option<String> {
    fn number<T: std::fmt::Debug>(values: &[T]) -> Option<String> {
        let [v] = values else {
            return None;
        };
        Some(format!("{v:?}"))
    }
    match value {
        NcAttrValue::Floats(v) => number(v),
        NcAttrValue::Doubles(v) => number(v),
        NcAttrValue::Bytes(v) => number(v),
        NcAttrValue::Shorts(v) => number(v),
        NcAttrValue::Ints(v) => number(v),
        NcAttrValue::Int64s(v) => number(v),
        NcAttrValue::UBytes(v) => number(v),
        NcAttrValue::UShorts(v) => number(v),
        NcAttrValue::UInts(v) => number(v),
        NcAttrValue::UInt64s(v) => number(v),
        _ => value.as_string(),
    }
}

fn attrs(attrs: &[NcAttribute]) -> Option<String> {
    if attrs.len() > 24 {
        return None;
    }
    let fields = attrs
        .iter()
        .map(|a| Some((a.name.clone(), scalar(&a.value)?)))
        .collect::<Option<Vec<_>>>()?;
    Some(attributes(&fields))
}

fn field(file: &Hdf5File, var: &NcVariable) -> Option<Field> {
    let name = format!("/{}", var.name);
    let source = file.dataset(&name).ok()?;
    let dtype = hdf::numeric(file, &source)?;
    let shape = var.dimensions.iter().map(|d| d.size).collect::<Vec<_>>();
    if shape != source.shape() || name.len() > 500 {
        return None;
    }
    let axes = var.dimensions.iter().map(|d| clean(&d.name, 48)).collect();
    // The Python reader masks default fill values except on byte variables.
    // Leave packed variables, ranges and special missing-value rules to it.
    let mut fill = default_fill(&var.dtype)?;
    let mut units = String::new();
    for attr in &var.attributes {
        match attr.name.as_str() {
            "units" => units = clean(&attr.value.as_string()?, 128),
            "_FillValue" => fill = Some(attr.value.as_f64()?),
            "scale_factor" | "add_offset" | "missing_value" | "valid_min" | "valid_max"
            | "valid_range" | "_Unsigned" => return None,
            _ => (),
        }
    }
    let detail = clean(&attrs(&var.attributes)?, 4096);
    Some(Field {
        name,
        shape,
        axes,
        dtype,
        units,
        coverage: Default::default(),
        compression: hdf::compression(file, &source)?,
        numeric: true,
        detail,
        source,
        fill,
    })
}

fn default_fill(dtype: &NcType) -> Option<Option<f64>> {
    Some(match dtype {
        NcType::Byte | NcType::UByte => None,
        NcType::Short => Some(-32767.),
        NcType::UShort => Some(u16::MAX as f64),
        NcType::Int => Some(-2147483647.),
        NcType::UInt => Some(u32::MAX as f64),
        NcType::Float | NcType::Double => Some(f32::from_bits(0x7cf00000) as f64),
        _ => return None,
    })
}

#[test]
fn numeric_attributes_retain_precision_and_never_drop_vector_elements() {
    assert_eq!(
        scalar(&NcAttrValue::Floats(vec![3.1])).as_deref(),
        Some("3.1")
    );
    assert_eq!(
        scalar(&NcAttrValue::Doubles(vec![-1.])).as_deref(),
        Some("-1.0")
    );
    assert!(scalar(&NcAttrValue::Ints(vec![0, 1, 2, 3])).is_none());
    assert!(scalar(&NcAttrValue::UBytes(vec![])).is_none());
}
