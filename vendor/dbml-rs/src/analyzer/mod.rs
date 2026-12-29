use alloc::collections::BTreeSet;
use alloc::string::ToString;
use alloc::vec::Vec;
use core::str::FromStr;

use self::err::*;
pub(crate) use self::err::Diagnostics;
use crate::DEFAULT_SCHEMA;
use crate::ast::*;

mod err;
mod helper;
mod indexer;

use helper::*;
use indexer::*;

/// Preview separate declarations only when the source has no shared name bindings.
pub(crate) fn analyze_preview(schema: &SchemaBlock, warnings: &mut Diagnostics) -> AnalyzerResult<()> {
  let Err(error) = analyze(schema, Some(warnings)) else { return Ok(()); };
  if error.kind != Err::DuplicateTableName
    || !schema.authored_blocks.iter().all(|block| {
      matches!(block, TopLevelBlock::Table(table) if table.ident.alias.is_none()
        && table.partials.is_empty()
        && table.cols.iter().all(|column| column.settings.as_ref().is_none_or(|settings| settings.refs.is_empty())))
    })
  {
    return Err(error);
  }

  warnings.push_message(
    &error.report,
    "Duplicate table name. The schema is invalid. The preview shows separate declarations in source order.",
  );
  for block in &schema.blocks {
    let standalone = SchemaBlock { input: schema.input, blocks: alloc::vec![block.clone()], ..Default::default() };
    analyze(&standalone, Some(warnings))?;
  }
  Ok(())
}

/// Represents a struct of indexing information after analyzing.
#[derive(Debug, Clone)]
pub struct AnalyzedIndexer {
  pub indexed_refs: Vec<IndexedRef>,
  pub indexer: Indexer,
}

/// Represents a reference to a table, indicating relationships between tables.
#[derive(Debug, Clone)]
pub struct TableRef {
  /// References that this table points to, such as foreign keys in its fields.
  pub ref_to: Vec<IndexedRef>,
  /// References to this table, indicating other tables that have foreign keys pointing to it.
  pub ref_by: Vec<IndexedRef>,
  /// Self-references within this table.
  pub ref_self: Vec<IndexedRef>,
}

/// Performs semantic checks of the unsanitized AST and returns an indexed metadata.
/// This function also mutates the internal structure of the AST by changing column types after validating.
///
///
/// # Arguments
///
/// * `schema_block` - A reference to the unsanitized AST representing the parsed DBML text.
///
/// # Returns
///
/// An `AnalyzerResult<AnalyzedIndexer>`, which is an alias for the result of semantic analysis.
/// It contains the indexing metadata for the collecting table relations and block names representing the parsed and analyzed DBML.
///
/// # Examples
///
/// ```rs
/// use dbml_rs::{parse_dbml, analyze};
///
/// let dbml_text = r#"
///     Table users {
///         id int
///         username varchar
///     }
/// "#;
///
/// let result = parse_dbml(dbml_text);
/// assert!(result.is_ok());
/// let ast = result.unwrap();
///
/// let analyzing_result = analyze(&ast);
/// // Now we can guarantee that `ast` is sanitized and semantically checked.
/// assert!(analyzing_result.is_ok());
/// let analyzed_indexer = analyzing_result.unwrap();
/// // of the parsed and analyzed DBML text.
/// ```
pub fn analyze(schema_block: &SchemaBlock, mut preview: Option<&mut Diagnostics>) -> AnalyzerResult<AnalyzedIndexer> {
  let input = schema_block.input;
  let projects = schema_block.projects();
  let tables = schema_block.tables();
  let table_groups = schema_block.table_groups();
  let refs = schema_block.refs();
  let enums = schema_block.enums();

  // check project block
  if projects.len() > 1 {
    throw_err(Err::DuplicateProjectSetting, &schema_block.span_range, input)?;
  }
  if let Some(project_block) = projects.first() {
    check_prop_duplicate_keys(&project_block.properties, input)?;
  }

  // collect tables
  let mut indexer = Indexer::default();
  let mut indexed_refs: Vec<_> = refs.into_iter().cloned().map(IndexedRef::from).collect();

  // start indexing the schema
  indexer.index_table(&tables, input)?;
  indexer.index_enums(&enums, input)?;
  indexer.index_table_groups(&table_groups, input)?;

  // index inside the table itself
  for table in &tables {
    let mut tmp_table_indexer = TableIndexer::default();

    // validate columns
    for col in &table.cols {
      if let Some(settings) = &col.settings {
        if settings.is_pk {
          if !tmp_table_indexer.pk_list.is_empty() {
            report(throw_err(Err::DuplicatePrimaryKey, &col.span_range, input), preview.as_deref_mut())?;
          }
          if settings.nullable == Some(Nullable::Null) {
            throw_err(Err::NullablePrimaryKey, &col.span_range, input)?;
          }
          if !col.r#type.arrays.is_empty() {
            throw_err(Err::ArrayPrimaryKey, &col.span_range, input)?;
          }

          tmp_table_indexer.pk_list.push(col.name.to_string.clone())
        }
        let filtered: BTreeSet<_> = settings
          .attributes
          .iter()
          .filter(|&a| ["not null", "null"].contains(&a.key.to_string.as_str()))
          .map(|a| &a.key.to_string)
          .collect();

        if filtered.len() == 2 {
          throw_err(Err::ConflictNullableSetting, &settings.span_range, input)?;
        }
      }

      // collect refs from columns
      let indexed_ref = IndexedRef::from_inline(
        col.settings.clone().map(|s| s.refs).unwrap_or_default(),
        &table.ident,
        &col.name,
      );

      indexed_refs.extend(indexed_ref);
    }

    // validate indexes block
    if let Some(indexes_block) = &table.indexes {
      for def in &indexes_block.defs {
        if def.cols.is_empty() {
          throw_err(Err::EmptyIndexesBlock, &indexes_block.span_range, input)?;
        }

        let idents: Vec<_> = def
          .cols
          .iter()
          .filter_map(|id| {
            match id {
              IndexesColumnType::String(s) => Some(s),
              _ => None,
            }
          })
          .cloned()
          .collect();
        let ident_strings: Vec<_> = idents.iter().map(|s| s.to_string.clone()).collect();

        for ident in &def.cols {
          if let IndexesColumnType::String(col_name) = ident {
            if !table.cols.iter().any(|col| col.name.to_string == col_name.to_string) {
              report(
                throw_err(
                  Err::IndexColumnNotFound {
                    table: table.ident.name.to_string.clone(),
                    column: col_name.to_string.clone(),
                  },
                  &col_name.span_range,
                  input,
                ),
                preview.as_deref_mut(),
              )?;
            }
          }
        }

        match &def.settings {
          Some(settings) => {
            check_attr_duplicate_keys(&settings.attributes, input)?;

            if settings.is_pk {
              if settings.is_unique {
                report(throw_err(Err::InvalidIndexesSetting, &settings.span_range, input), preview.as_deref_mut())?;
              }
              if !tmp_table_indexer.pk_list.is_empty() {
                report(throw_err(Err::DuplicatePrimaryKey, &def.span_range, input), preview.as_deref_mut())?;
              }

              tmp_table_indexer.pk_list.extend(ident_strings.clone())
            } else if settings.is_unique {
              if tmp_table_indexer
                .unique_list
                .iter()
                .any(|uniq_item| eq_elements(uniq_item.iter(), ident_strings.iter()))
              {
                report(throw_err(Err::DuplicateUniqueKey, &def.span_range, input), preview.as_deref_mut())?;
              }

              tmp_table_indexer
                .unique_list
                .push(ident_strings.clone().into_iter().collect())
            }

            if settings.r#type.is_some() {
              if tmp_table_indexer
                .indexed_list
                .iter()
                .any(|other| same_index_members(other, def) && other.settings.as_ref().and_then(|settings| settings.r#type.as_ref()) == settings.r#type.as_ref())
              {
                throw_err(Err::DuplicateIndexKey, &def.span_range, input)?;
              }

              tmp_table_indexer.indexed_list.push(def);
            }
          }
          None => {
            if tmp_table_indexer
              .indexed_list
              .iter()
              .any(|other| same_index_members(other, def))
            {
              throw_err(Err::DuplicateIndexKey, &def.span_range, input)?;
            }

            tmp_table_indexer.indexed_list.push(def)
          }
        };
      }
    }
  }

  if indexed_refs.iter().map(|reference| reference.lhs.compositions.len().max(reference.rhs.compositions.len())).sum::<usize>() > 2048 {
    throw_err(Err::RelationshipBudget, &schema_block.span_range, input)?;
  }

  // validate table column types
  let tables = tables
    .into_iter()
    .map(|table| {
      let cols = table.cols
        .clone()
        .into_iter()
        .map(|col| {
          let type_name = match resolve_named_type(&col, table, &indexer, input) {
            Ok(type_name) => type_name,
            Err(error) => {
              report(Err(error), preview.as_deref_mut())?;
              ColumnTypeName::Raw(col.r#type.raw.clone())
            }
          };

          // TODO: add more validation
          if let Some(ColumnSettings { attributes, default: Some(default_value), .. }) = &col.settings {
            let span_range = attributes.iter()
              .find_map(|attr| {
                (attr.key.to_string == "default").then(|| attr.value.as_ref().map(|v| &v.span_range))
              })
              .and_then(|opt_span| opt_span)
              .unwrap_or_else(|| unreachable!("default value is missing"));

            // validate default value association with a col type
            match default_value {
              Value::Enum(_) => (),
              Value::String(val) => {
                let err = Err::InvalidDefaultValue { raw_value: val.clone(), raw_type: col.r#type.raw.clone() };

                // TODO: validate which type can be strings

                // validate fixed and variable length data type
                match type_name {
                  ColumnTypeName::Bit
                  | ColumnTypeName::Char
                  if matches!(col.r#type.args.first(), Some(Value::Integer(len)) if val.chars().count() as i64 != *len) => {
                    throw_err(err.clone(), &span_range, input)?;
                  }
                  ColumnTypeName::Varbit
                  | ColumnTypeName::VarChar
                  if matches!(col.r#type.args.first(), Some(Value::Integer(cap)) if val.chars().count() as i64 > *cap) => {
                    throw_err(err.clone(), &span_range, input)?;
                  }
                  _ => ()
                };
              },
              Value::Integer(val) => {
                let err = Err::DataTypeExceeded { raw_type: col.r#type.raw.clone() };

                // TODO: validate which type can be numbers

                match type_name {
                  ColumnTypeName::SmallInt
                  if (*val > i16::MAX as i64) || (*val < i16::MIN as i64) => {
                    throw_err(err.clone(), &span_range, input)?;
                  }
                  ColumnTypeName::Integer
                  if (*val > i32::MAX as i64) || (*val < i32::MIN as i64) => {
                    throw_err(err.clone(), &span_range, input)?;
                  }
                  ColumnTypeName::BigInt
                  if val.overflowing_add(1).1 || val.overflowing_sub(1).1 => {
                    throw_err(err.clone(), &span_range, input)?;
                  }
                  _ => ()
                };
              },
              Value::Decimal(_) => (),
              Value::Bool(val) => {
                if ![ColumnTypeName::Bool].contains(&type_name) {
                  throw_err(Err::InvalidDefaultValue { raw_value: val.to_string(), raw_type: col.r#type.raw.clone() }, &span_range, input)?;
                }
              }
              Value::HexColor(_) => (),
              Value::Expr(_) => (),
              Value::Null => {
                if !col.settings.as_ref().is_some_and(|s| s.nullable == Some(Nullable::Null)) {
                  throw_err(Err::DefaultNullInNonNullable, &span_range, input)?;
                }
              }
            }
          }

          Ok(TableColumn {
            r#type: ColumnType {
              type_name,
              ..col.r#type
            },
            ..col
          })
        })
        .collect::<AnalyzerResult<_>>()?;

      Ok(TableBlock { cols, ..table.clone() })
    })
    .collect::<AnalyzerResult<_>>()?;

  // validate ref
  for indexed_ref in &indexed_refs {
    if let Some(settings) = &indexed_ref.settings {
      check_attr_duplicate_keys(&settings.attributes, input)?;
    }

    report(indexed_ref.validate_ref_type(&tables, &indexer, input), preview.as_deref_mut())?;

    let count = indexed_refs
      .iter()
      .filter(|other_indexed_ref| indexed_ref.occupy_same_column(other_indexed_ref, &indexer))
      .count();

    if count != 1 {
      report(throw_err(Err::ConflictRelation, &indexed_ref.span_range, input), preview.as_deref_mut())?;
    }
  }

  Ok(AnalyzedIndexer { indexed_refs, indexer })
}


fn resolve_named_type(
  col: &TableColumn,
  table: &TableBlock,
  indexer: &Indexer,
  input: &str,
) -> AnalyzerResult<ColumnTypeName> {
  let ty = &col.r#type;
  let ColumnTypeName::Raw(name) = &ty.type_name else {
    unreachable!("preprocessing data type name is not raw");
  };
  if ty.schema.is_none() && let Ok(builtin) = ColumnTypeName::from_str(&name.to_ascii_lowercase()) {
    validate_builtin_arguments(ty, &builtin, name, input)?;
    return Ok(builtin);
  }

  let namespace = ty.schema.as_ref().or(table.ident.schema.as_ref())
    .map_or(DEFAULT_SCHEMA, |schema| schema.to_string.as_str());
  let enumeration = indexer.enum_members(namespace, name).map(|members| (namespace, members))
    .or_else(|| {
      if ty.schema.is_none() && namespace != DEFAULT_SCHEMA {
        indexer.enum_members(DEFAULT_SCHEMA, name).map(|members| (DEFAULT_SCHEMA, members))
      } else {
        None
      }
    });
  let default = col.settings.as_ref().and_then(|settings| {
    settings.attributes.iter()
      .find(|attribute| attribute.key.to_string == "default")
      .and_then(|attribute| attribute.value.as_ref())
  });
  let Some((namespace, members)) = enumeration else {
    if default.is_some_and(|value| matches!(value.value, Value::Enum(_) | Value::String(_))) {
      throw_err(Err::EnumNotFound, &ty.span_range, input)?;
    }
    return Ok(ColumnTypeName::Raw(ty.raw.clone()));
  };
  let qualified = format!("{namespace}.{name}");
  if let Some(default) = default {
    validate_enum_default(default, members, name, &qualified, input)?;
  }
  Ok(ColumnTypeName::Enum(qualified))
}

fn validate_builtin_arguments(
  ty: &ColumnType, builtin: &ColumnTypeName, name: &str, input: &str,
) -> AnalyzerResult<()> {
  if ty.args.is_empty() {
    return Ok(());
  }
  let expected = match builtin {
    ColumnTypeName::VarChar | ColumnTypeName::Char | ColumnTypeName::Time
    | ColumnTypeName::Timestamp | ColumnTypeName::Timetz | ColumnTypeName::Timestamptz
    | ColumnTypeName::Bit | ColumnTypeName::Varbit => 1,
    ColumnTypeName::Decimal => 2,
    _ => 0,
  };
  if ty.args.len() != expected as usize {
    return throw_err(Err::InvalidDataTypeArguments { raw_type: name.into(), n_arg: expected }, &ty.span_range, input);
  }
  if !ty.args.iter().all(|arg| matches!(arg, Value::Integer(_))) {
    return throw_err(Err::InvalidArgumentValue, &ty.span_range, input);
  }
  Ok(())
}

fn validate_enum_default(
  default: &Literal, members: &BTreeSet<alloc::string::String>, name: &str,
  qualified: &str, input: &str,
) -> AnalyzerResult<()> {
  let member = match &default.value {
    Value::Enum(value) => value
      .strip_prefix(&format!("{qualified}."))
      .or_else(|| value.strip_prefix(&format!("{name}.")))
      .unwrap_or(value),
    Value::Null | Value::Expr(_) => return Ok(()),
    Value::String(value) => value,
    _ => return throw_err(Err::EnumValueNotFound, &default.span_range, input),
  };
  if members.contains(member) {
    Ok(())
  } else {
    throw_err(Err::EnumValueNotFound, &default.span_range, input)
  }
}

#[cfg(test)]
mod preview_regressions {
  #[test]
  fn string_defaults_allow_unspecified_lengths_and_count_characters() {
    for ty in ["varchar", "char", "varbit", "bit"] {
      let source = alloc::format!("Table sample {{ value {ty} [default: '1'] }}");
      assert!(crate::parse_dbml(&source).is_ok(), "{source}");
    }
    for ty in ["varchar(1)", "char(1)"] {
      let source = alloc::format!("Table sample {{ value {ty} [default: '界'] }}");
      assert!(crate::parse_dbml(&source).is_ok(), "{source}");
      let source = alloc::format!("Table sample {{ value {ty} [default: 'ab'] }}");
      assert!(crate::parse_dbml(&source).is_err(), "{source}");
    }
  }
}
