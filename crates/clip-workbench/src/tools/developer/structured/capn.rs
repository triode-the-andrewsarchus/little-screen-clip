//! Runtime equivalents of Cap'n Proto's generated struct accessors. The schema
//! compiler allocates offsets in ordinal order, including holes between fields.
use super::{
    Result, Value,
    schema::{Field, LIMIT, Record, Schema, Ty},
};
use base64::prelude::*;
use capnp::{
    message::{Builder, ReaderOptions},
    private::layout::{PointerBuilder, PointerReader, PrimitiveElement, StructReader, StructSize},
    serialize, serialize_packed,
    traits::{FromPointerBuilder, FromPointerReader},
};
use capnp_compiler::{
    ast::{DeclBody, Declaration, ExprKind},
    layout::{Layout, Scope},
    lexer, parser,
};

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(super) fn parse(text: &str) -> Result<Vec<Record>> {
    let source = text.as_bytes();
    let statements =
        lexer::lex(source, "input.capnp").map_err(|errors| errors[0].render(Some(source)))?;
    let (file, errors) = parser::parse_file(&statements, "input.capnp", false);
    if let Some(e) = errors.first() {
        return Err(e.render(Some(source)));
    }
    file.root.nested.iter().map(|decl| record(decl)).collect()
}

fn record(decl: &Declaration) -> Result<Record> {
    if decl.body != DeclBody::Struct || !decl.parameters.is_empty() {
        return Err("Use self-contained, non-generic Cap’n Proto structs".into());
    }
    let mut ordered = decl.nested.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|d| d.ordinal());
    let mut fields = Vec::new();
    for (i, member) in ordered.into_iter().enumerate() {
        let DeclBody::Field { ty, default_value } = &member.body else {
            return Err("Only ordinary fields are supported. Move nested structs to the top level and remove unions or groups".into());
        };
        if default_value.is_some() {
            return Err("Explicit Cap’n Proto field defaults are unsupported".into());
        }
        if member.ordinal() != Some(i as u64) {
            return Err(format!("Expected ordinal @{i} on {}", member.name.value));
        }
        let (kind, count) = match &ty.kind {
            ExprKind::Application { function, params }
                if matches!(&function.kind,ExprKind::RelativeName(n) if n=="List")
                    && params.len() == 1 =>
            {
                (&params[0].value.kind, Some(0))
            }
            k => (k, None),
        };
        let ExprKind::RelativeName(name) = kind else {
            return Err("Expected a named type or a List of scalars".into());
        };
        fields.push(Field {
            name: member.name.value.clone(),
            ty: Ty::capnp(name),
            count,
        });
    }
    Ok(Record {
        name: decl.name.value.clone(),
        fields,
    })
}

fn layout(record: &Record) -> (StructSize, Vec<usize>) {
    let mut l = Layout::new();
    let mut offsets = Vec::new();
    for f in &record.fields {
        let offset = if f.count.is_some() || f.ty.width() == 0 {
            l.add_pointer(Scope::Top)
        } else {
            let bits = if f.ty == Ty::Bool {
                1
            } else {
                f.ty.width() * 8
            };
            l.add_data(Scope::Top, bits.ilog2())
        };
        offsets.push(offset as usize);
    }
    (
        StructSize {
            data: l.data_word_count as u16,
            pointers: l.pointer_count as u16,
        },
        offsets,
    )
}

struct RootReader<'a>(StructReader<'a>);
impl<'a> FromPointerReader<'a> for RootReader<'a> {
    fn get_from_pointer(
        p: &PointerReader<'a>,
        default: Option<&'a [capnp::Word]>,
    ) -> capnp::Result<Self> {
        Ok(Self(p.get_struct(default)?))
    }
}

struct RootBuilder<'a>(PointerBuilder<'a>);
impl<'a> FromPointerBuilder<'a> for RootBuilder<'a> {
    fn init_pointer(p: PointerBuilder<'a>, _: u32) -> Self {
        Self(p)
    }
    fn get_from_pointer(
        p: PointerBuilder<'a>,
        _: Option<&'a [capnp::Word]>,
    ) -> capnp::Result<Self> {
        Ok(Self(p))
    }
}

pub(super) fn decode(schema: &Schema, mut bytes: &[u8], packed: bool) -> Result<Value> {
    let options = ReaderOptions {
        traversal_limit_in_words: Some(131_072),
        nesting_limit: 32,
    };
    let msg = if packed {
        serialize_packed::read_message(&mut bytes, options)
    } else {
        serialize::read_message(&mut bytes, options)
    }
    .map_err(error)?;
    if !bytes.is_empty() {
        return Err("Trailing bytes after one Cap’n Proto message".into());
    }
    let mut budget = LIMIT;
    let root = msg.get_root::<RootReader>().map_err(error)?;
    read(schema, schema.root(), root.0, &mut budget)
}

fn read(
    schema: &Schema,
    record: &Record,
    s: StructReader<'_>,
    budget: &mut usize,
) -> Result<Value> {
    let mut obj = serde_json::Map::new();
    let (_, offsets) = layout(record);
    for (field, offset) in record.fields.iter().zip(offsets) {
        let v = if field.count.is_some() {
            read_list(s.get_pointer_field(offset), &field.ty, budget)?
        } else {
            match &field.ty {
                Ty::Text(_) => Value::from(
                    s.get_pointer_field(offset)
                        .get_text(None)
                        .map_err(error)?
                        .to_str()
                        .map_err(error)?,
                ),
                Ty::Data => Value::from(
                    BASE64_STANDARD
                        .encode(s.get_pointer_field(offset).get_data(None).map_err(error)?),
                ),
                Ty::Named(n) => read(
                    schema,
                    schema.record(n)?,
                    s.get_pointer_field(offset)
                        .get_struct(None)
                        .map_err(error)?,
                    budget,
                )?,
                Ty::Bool => Value::Bool(s.get_bool_field(offset)),
                ty => ty.value(match ty.width() {
                    1 => u64::from(s.get_data_field::<u8>(offset)),
                    2 => u64::from(s.get_data_field::<u16>(offset)),
                    4 => u64::from(s.get_data_field::<u32>(offset)),
                    _ => s.get_data_field::<u64>(offset),
                })?,
            }
        };
        obj.insert(field.name.clone(), v);
    }
    Ok(Value::Object(obj))
}

fn take_items(budget: &mut usize, n: usize) -> Result<()> {
    *budget = budget.checked_sub(n).ok_or("Too many list elements")?;
    Ok(())
}

fn read_list(p: PointerReader<'_>, ty: &Ty, budget: &mut usize) -> Result<Value> {
    fn scalar<T: PrimitiveElement + Into<u64>>(
        p: PointerReader<'_>,
        ty: &Ty,
        budget: &mut usize,
    ) -> Result<Value> {
        let list = p.get_list(T::element_size(), None).map_err(error)?;
        take_items(budget, list.len() as usize)?;
        let values = (0..list.len())
            .map(|i| ty.value(T::get(&list, i).into()))
            .collect::<Result<_>>()?;
        Ok(Value::Array(values))
    }
    match ty {
        Ty::Text(_) => {
            let l = capnp::text_list::Reader::get_from_pointer(&p, None).map_err(error)?;
            take_items(budget, l.len() as usize)?;
            l.iter()
                .map(|x| Ok(Value::from(x.map_err(error)?.to_str().map_err(error)?)))
                .collect::<Result<_>>()
                .map(Value::Array)
        }
        Ty::Data => {
            let l = capnp::data_list::Reader::get_from_pointer(&p, None).map_err(error)?;
            take_items(budget, l.len() as usize)?;
            l.iter()
                .map(|x| Ok(Value::from(BASE64_STANDARD.encode(x.map_err(error)?))))
                .collect::<Result<_>>()
                .map(Value::Array)
        }
        Ty::Bool => scalar::<bool>(p, ty, budget),
        _ => match ty.width() {
            1 => scalar::<u8>(p, ty, budget),
            2 => scalar::<u16>(p, ty, budget),
            4 => scalar::<u32>(p, ty, budget),
            _ => scalar::<u64>(p, ty, budget),
        },
    }
}

pub(super) fn encode(schema: &Schema, v: &Value, packed: bool) -> Result<Vec<u8>> {
    let mut msg = Builder::new_default();
    let mut budget = LIMIT;
    write(
        schema,
        schema.root(),
        msg.init_root::<RootBuilder>().0,
        v,
        &mut budget,
    )?;
    if !packed {
        return Ok(serialize::write_message_to_words(&msg));
    }
    let mut bytes = Vec::new();
    serialize_packed::write_message(&mut bytes, &msg).map_err(error)?;
    Ok(bytes)
}

fn write(
    schema: &Schema,
    record: &Record,
    p: PointerBuilder<'_>,
    v: &Value,
    budget: &mut usize,
) -> Result<()> {
    record.check_keys(v)?;
    let (size, offsets) = layout(record);
    let mut s = p.init_struct(size);
    for (field, offset) in record.fields.iter().zip(offsets) {
        let Some(value) = v.get(&field.name) else {
            continue;
        };
        if field.count.is_some() || field.ty.width() == 0 {
            write_pointer(
                schema,
                field,
                s.reborrow().get_pointer_field(offset),
                value,
                budget,
            )
            .map_err(|e| format!("{} · {e}", field.name))?;
        } else {
            let bits = field
                .ty
                .bits(value)
                .map_err(|e| format!("{} · {e}", field.name))?;
            match field.ty.width() {
                1 if field.ty == Ty::Bool => s.set_bool_field(offset, bits != 0),
                1 => s.set_data_field(offset, bits as u8),
                2 => s.set_data_field(offset, bits as u16),
                4 => s.set_data_field(offset, bits as u32),
                _ => s.set_data_field(offset, bits),
            }
        }
    }
    Ok(())
}

fn text(v: &Value) -> Result<&str> {
    v.as_str().ok_or_else(|| "Expected a string".into())
}
fn data(v: &Value) -> Result<Vec<u8>> {
    BASE64_STANDARD.decode(text(v)?).map_err(error)
}

fn write_pointer(
    schema: &Schema,
    f: &Field,
    mut p: PointerBuilder<'_>,
    v: &Value,
    budget: &mut usize,
) -> Result<()> {
    if f.count.is_some() {
        let a = v.as_array().ok_or("Expected an array")?;
        take_items(budget, a.len())?;
        return write_list(p, &f.ty, a);
    }
    match &f.ty {
        Ty::Text(_) => p.set_text(text(v)?.into()),
        Ty::Data => p.set_data(&data(v)?),
        Ty::Named(name) => write(schema, schema.record(name)?, p, v, budget)?,
        _ => return Err("Expected a pointer field".into()),
    }
    Ok(())
}

fn write_list(p: PointerBuilder<'_>, ty: &Ty, values: &[Value]) -> Result<()> {
    fn scalar<T: PrimitiveElement>(
        p: PointerBuilder<'_>,
        ty: &Ty,
        values: &[Value],
        cast: fn(u64) -> T,
    ) -> Result<()> {
        let l = p.init_list(T::element_size(), values.len() as u32);
        for (i, v) in values.iter().enumerate() {
            T::set(&l, i as u32, cast(ty.bits(v)?));
        }
        Ok(())
    }
    match ty {
        Ty::Text(_) => {
            let mut l = capnp::text_list::Builder::init_pointer(p, values.len() as u32);
            for (i, v) in values.iter().enumerate() {
                l.set(i as u32, text(v)?);
            }
            Ok(())
        }
        Ty::Data => {
            let mut l = capnp::data_list::Builder::init_pointer(p, values.len() as u32);
            for (i, v) in values.iter().enumerate() {
                l.set(i as u32, &data(v)?);
            }
            Ok(())
        }
        Ty::Bool => scalar(p, ty, values, |n| n != 0),
        _ => match ty.width() {
            1 => scalar(p, ty, values, |n| n as u8),
            2 => scalar(p, ty, values, |n| n as u16),
            4 => scalar(p, ty, values, |n| n as u32),
            _ => scalar(p, ty, values, |n| n),
        },
    }
}
