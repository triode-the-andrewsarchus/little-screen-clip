use super::{
    Result, Value,
    schema::{Field, LIMIT, Record, Schema, Ty},
};
use prost_reflect::{
    Cardinality, DescriptorPool, DynamicMessage, FieldDescriptor, Kind, MessageDescriptor,
    ReflectMessage, SerializeOptions, prost::Message,
};

pub(super) fn parse(text: &str) -> Result<Schema> {
    let file = protox_parse::parse("input.proto", text)
        .or_else(|original| {
            // Accept a bare proto3 message copied without the syntax line.
            protox_parse::parse("input.proto", &format!("syntax = \"proto3\";\n{text}"))
                .map_err(|_| original)
        })
        .map_err(|e| format!("Protobuf · {e}"))?;
    if !file.dependency.is_empty() {
        return Err("Paste a self-contained Protobuf definition without imports".into());
    }
    if !file.extension.is_empty() || !file.service.is_empty() {
        return Err("Provide message definitions without services or extensions".into());
    }
    let mut pool = DescriptorPool::new();
    pool.add_file_descriptor_proto(file)
        .map_err(|e| e.to_string())?;
    let root = pool
        .files()
        .next()
        .and_then(|file| file.messages().next())
        .ok_or("Expected a Protobuf message")?;
    let mut records = Vec::new();
    for desc in std::iter::once(root.clone()).chain(pool.all_messages().filter(|m| m != &root)) {
        let fields = desc.fields().map(field).collect::<Result<_>>()?;
        records.push(Record {
            name: desc.name().into(),
            fields,
        });
    }
    Ok(Schema {
        records,
        descriptor: Some(root),
    })
}

fn field(f: FieldDescriptor) -> Result<Field> {
    if f.is_map() || f.is_group() || f.containing_oneof().is_some_and(|o| !o.is_synthetic()) {
        return Err(format!(
            "Maps, groups and oneof fields are unsupported ({})",
            f.name()
        ));
    }
    let ty = match f.kind() {
        Kind::Bool => Ty::Bool,
        Kind::Int32 | Kind::Sint32 | Kind::Sfixed32 => Ty::I32,
        Kind::Int64 | Kind::Sint64 | Kind::Sfixed64 => Ty::I64,
        Kind::Uint32 | Kind::Fixed32 => Ty::U32,
        Kind::Uint64 | Kind::Fixed64 => Ty::U64,
        Kind::Float => Ty::F32,
        Kind::Double => Ty::F64,
        Kind::String => Ty::Text(0),
        Kind::Bytes => Ty::Data,
        Kind::Message(m) => Ty::Named(m.name().into()),
        Kind::Enum(_) => return Err(format!("Unsupported Protobuf enum field {}", f.name())),
    };
    Ok(Field {
        name: f.name().into(),
        ty,
        count: f.is_list().then_some(0),
    })
}

fn check(msg: &DynamicMessage, budget: &mut usize) -> Result<()> {
    if let Some(f) = msg.unknown_fields().next() {
        return Err(format!(
            "Unknown Protobuf field {}. Check your definition",
            f.number()
        ));
    }
    for f in msg.descriptor().fields() {
        if f.cardinality() == Cardinality::Required && !msg.has_field(&f) {
            return Err(format!("Missing required Protobuf field {}", f.name()));
        }
    }
    for (_, v) in msg.fields() {
        match v {
            prost_reflect::Value::Message(nested) => check(nested, budget)?,
            prost_reflect::Value::List(items) => {
                *budget = budget
                    .checked_sub(items.len())
                    .ok_or("Too many repeated values")?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn decode(desc: &MessageDescriptor, bytes: &[u8]) -> Result<Value> {
    let msg = DynamicMessage::decode(desc.clone(), bytes).map_err(|e| e.to_string())?;
    let mut budget = LIMIT;
    check(&msg, &mut budget)?;
    let options = SerializeOptions::new()
        .use_proto_field_name(true)
        .stringify_64_bit_integers(false)
        .skip_default_fields(false);
    msg.serialize_with_options(serde_json::value::Serializer, &options)
        .map_err(|e| e.to_string())
}

pub(super) fn encode(desc: &MessageDescriptor, value: &Value) -> Result<Vec<u8>> {
    let msg = DynamicMessage::deserialize(desc.clone(), value).map_err(|e| e.to_string())?;
    let mut budget = LIMIT;
    check(&msg, &mut budget)?;
    Ok(msg.encode_to_vec())
}
