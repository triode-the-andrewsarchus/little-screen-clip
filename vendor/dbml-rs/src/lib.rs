#![forbid(unsafe_code)]
#![forbid(clippy::all)]
#![no_std]

#[cfg(feature = "std")]
extern crate std;

use ast::SchemaBlock;
use pest::error::Error as ParseError;

extern crate derive_more;

#[macro_use]
extern crate pest_derive;

#[macro_use]
extern crate alloc;

// Keep upstream optional introspection types intact. This integration consumes
// validation, not the private analysis result or optional relation utilities.
#[allow(dead_code)]
pub(crate) mod analyzer;
pub mod ast;
pub(crate) mod parser;
#[cfg(not(feature = "utils"))]
#[allow(dead_code)]
pub(crate) mod utils;
#[cfg(feature = "utils")]
pub mod utils;

use analyzer::*;
pub use parser::parse as parse_dbml_unchecked;

/// Default database schema if not specified in a DBML file.
pub const DEFAULT_SCHEMA: &str = "public";

/// Parses and validates DBML for editing.
///
/// # Errors
///
/// Returns a source diagnostic on a syntax, resolution or semantic error.
///
/// # Examples
///
/// ```rust
/// let schema = dbml_rs::parse_dbml("Table users { id int [pk] }").unwrap();
/// assert_eq!(schema.tables().len(), 1);
/// ```
pub fn parse_dbml(input: &str) -> Result<SchemaBlock<'_>, ParseError<parser::Rule>> {
  let mut ast = parse_dbml_unchecked(input)?;
  parser::resolve(&mut ast)?;
  parser::validate_records(&ast, None)?;

  analyze(&ast, None).map(|_| ast).map_err(|error| *error.report)
}

/// Parses a resolved DBML schema for display.
///
/// Returns source locations for recoverable constraints alongside the schema.
/// Use [`parse_dbml`] to validate edits.
///
/// # Errors
///
/// Returns a source diagnostic for malformed syntax, unresolved relationship
/// endpoints, ambiguous references or exceeded structural limits. An index
/// referring to an undeclared column remains visible with a warning. A document
/// containing only independent tables can show repeated names as separate
/// declarations with an invalid-schema warning.
///
/// # Examples
///
/// ```rust
/// let source = "Table users { id int } Table posts { user_id int [ref: > users.id] }";
/// let (schema, warnings) = dbml_rs::parse_dbml_preview(source).unwrap();
/// assert_eq!(schema.tables().len(), 2);
/// assert!(warnings[0].contains("Invalid foreign key"));
/// assert!(dbml_rs::parse_dbml(source).is_err());
/// ```
pub fn parse_dbml_preview(input: &str) -> Result<(SchemaBlock<'_>, alloc::vec::Vec<alloc::string::String>), ParseError<parser::Rule>> {
  let mut ast = parse_dbml_unchecked(input)?;
  parser::resolve(&mut ast)?;
  let mut record_warning = None;
  parser::validate_records(&ast, Some(&mut record_warning))?;
  let mut warnings = Diagnostics::default();
  if let Some(error) = record_warning {
    warnings.push(&error);
  }
  analyze_preview(&ast, &mut warnings).map_err(|error| *error.report)?;
  Ok((ast, warnings.finish()))
}
