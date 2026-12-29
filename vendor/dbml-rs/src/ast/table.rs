use alloc::string::String;
use alloc::vec::Vec;
use core::str::FromStr;

use super::*;

/// Represents a block of table.
#[derive(Debug, Clone, Default)]
pub struct TableBlock {
  /// The range of the span in the source text.
  pub span_range: SpanRange,
  /// Columns or fields of the table.
  pub cols: Vec<TableColumn>,
  /// The identifier for the table.
  pub ident: TableIdent,
  /// The note block associated with the table block.
  pub note: Option<NoteBlock>,
  /// The indexes block.
  pub indexes: Option<IndexesBlock>,
  /// Authored table checks. Expressions are retained as literal text.
  pub checks: Vec<CheckConstraint>,
  /// Authored partial injections, in body order relative to local columns.
  pub partials: Vec<PartialInjection>,
  /// Inline record declarations (one at most after validation).
  pub records: Vec<RecordsBlock>,
  /// The settings for the table.
  pub settings: Option<TableSettings>,
}

#[derive(Debug, Clone)]
pub struct CheckConstraint {
  pub expression: Literal,
  pub attributes: Vec<Attribute>,
}

/// Represents settings of the table.
#[derive(Debug, Clone, Default)]
pub struct TableSettings {
  /// The range of the span in the source text.
  pub span_range: SpanRange,
  /// A vector of key and optional value pairs representing attributes of the table.
  pub attributes: Vec<Attribute>,
}

/// Represents a single column or field of the table.
#[derive(Debug, Clone, Default)]
pub struct TableColumn {
  /// The range of the span in the source text.
  pub span_range: SpanRange,
  /// The column name.
  pub name: Ident,
  /// The data type of the column.
  pub r#type: ColumnType,
  /// The settings of the column.
  pub settings: Option<ColumnSettings>,
}

/// Represents details of the table column.
#[derive(Debug, Clone, Default)]
pub struct ColumnType {
  /// The range of the span in the source text.
  pub span_range: SpanRange,
  /// The raw type including type name, args, and arrays.
  pub raw: String,
  /// Schema qualifier for a named type or enum, when authored.
  pub schema: Option<Ident>,
  /// The parsed data type.
  pub type_name: ColumnTypeName,
  /// Type arguments.
  pub args: Vec<Value>,
  /// Type arrays.
  pub arrays: Vec<Option<u32>>,
}

/// Represents data types of the database.
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub enum ColumnTypeName {
  /// An initial value (default).
  /// This should not present as a final parsing result.
  #[default]
  Undef,
  /// A type waiting to be parsed and validated.
  Raw(String),
  Enum(String),
  Bit,
  Varbit,
  Char,
  VarChar,
  Box,
  Cidr,
  Circle,
  Inet,
  Line,
  LineSegment,
  MacAddr,
  MacAddr8,
  Money,
  Path,
  PGLongSequenceNumber,
  PGSnapshot,
  Point,
  Polygon,
  TSQuery,
  TSVector,
  SmallSerial,
  Serial,
  BigSerial,
  SmallInt,
  Integer,
  BigInt,
  Real,
  DoublePrecision,
  Bool,
  ByteArray,
  Date,
  Text,
  Time,
  Timetz,
  Timestamp,
  Timestamptz,
  Uuid,
  Json,
  Jsonb,
  Decimal,
  Xml,
}

impl ColumnTypeName {
  /// PostgreSQL serial columns use an integer plus a sequence default.
  /// The referencing column does not have to generate its own values.
  pub(crate) fn storage_type(&self) -> &Self {
    match self {
      Self::SmallSerial => &Self::SmallInt,
      Self::Serial => &Self::Integer,
      Self::BigSerial => &Self::BigInt,
      other => other,
    }
  }
}

impl FromStr for ColumnTypeName {
  type Err = ();

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    let v = match s {
      "bit" => Self::Bit,
      "varbit" | "bit varying" => Self::Varbit,
      "char" | "character" => Self::Char,
      "varchar" | "character varying" => Self::VarChar,
      "box" => Self::Box,
      "cidr" => Self::Cidr,
      "circle" => Self::Circle,
      "inet" => Self::Inet,
      "line" => Self::Line,
      "lseg" => Self::LineSegment,
      "macaddr" => Self::MacAddr,
      "macaddr8" => Self::MacAddr8,
      "money" => Self::Money,
      "path" => Self::Path,
      "pg_lsn" => Self::PGLongSequenceNumber,
      "pg_snapshot" => Self::PGSnapshot,
      "point" => Self::Point,
      "polygon" => Self::Polygon,
      "tsquery" => Self::TSQuery,
      "tsvector" => Self::TSVector,
      "smallserial" | "serial2" => Self::SmallSerial,
      "serial" | "serial4" => Self::Serial,
      "bigserial" | "serial8" => Self::BigSerial,
      "smallint" | "int2" => Self::SmallInt,
      "integer" | "int" | "int4" => Self::Integer,
      "bigint" | "int8" => Self::BigInt,
      "real" | "float4" => Self::Real,
      "double precision" | "float8" => Self::DoublePrecision,
      "bool" | "boolean" => Self::Bool,
      "bytea" => Self::ByteArray,
      "date" => Self::Date,
      "text" | "string" => Self::Text,
      "time" | "time without time zone" => Self::Time,
      "timetz" | "time with time zone" => Self::Timetz,
      "datetime" | "timestamp" | "timestamp without time zone" => Self::Timestamp,
      "timestamptz" | "timestamp with time zone" => Self::Timestamptz,
      "uuid" => Self::Uuid,
      "json" => Self::Json,
      "jsonb" => Self::Jsonb,
      "decimal" | "numeric" => Self::Decimal,
      "xml" => Self::Xml,
      _ => return Err(()),
    };

    Ok(v)
  }
}

/// Represents settings of a column.
#[derive(Debug, Clone, Default)]
pub struct ColumnSettings {
  /// The range of the span in the source text.
  pub span_range: SpanRange,
  /// A vector of key and optional value pairs representing attributes of the column.
  pub attributes: Vec<Attribute>,
  /// A boolean indicating if the column is a primary key.
  pub is_pk: bool,
  /// A boolean indicating if the column is unique.
  pub is_unique: bool,
  /// An enum indicating the nullable status of the column.
  pub nullable: Option<Nullable>,
  /// A boolean indicating if the column is incremental.
  pub is_incremental: bool,
  /// A note associated with the column.
  pub note: Option<String>,
  /// A default value for the column.
  pub default: Option<Value>,
  /// A vector of inline references associated with the column.
  pub refs: Vec<RefInline>,
}

/// Represents a table identifier.
#[derive(Debug, Clone, Default)]
pub struct TableIdent {
  /// The range of the span in the source text.
  pub span_range: SpanRange,
  /// The name of the table.
  pub name: Ident,
  /// The schema of the table, if specified.
  pub schema: Option<Ident>,
  /// The alias for the table.
  pub alias: Option<Ident>,
}

/// A partial injection at an authored table-body position.
#[derive(Debug, Clone, Default)]
pub struct PartialInjection {
  pub span_range: SpanRange,
  pub name: Ident,
  pub order: usize,
}

/// A named, reusable table definition. Its authored fields are never discarded.
#[derive(Debug, Clone, Default)]
pub struct TablePartial {
  pub span_range: SpanRange,
  pub name: Ident,
  pub definition: TableBlock,
}

/// CSV records retain raw literals and expression text; nothing is executed.
#[derive(Debug, Clone, Default)]
pub struct RecordsBlock {
  pub span_range: SpanRange,
  pub table: Option<TableIdent>,
  pub columns: Vec<Ident>,
  pub rows: Vec<Vec<Literal>>,
  pub settings: Vec<Attribute>,
  pub example: bool,
}
