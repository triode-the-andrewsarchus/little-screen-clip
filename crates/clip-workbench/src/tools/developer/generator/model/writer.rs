use super::{Cell, Format};
const LIMIT: usize = 16 * 1024 * 1024;
fn check_size(bytes: usize) -> Result<(), String> {
    if bytes > LIMIT {
        Err("Output exceeds 16 MiB. Reduce rows, fields or text lengths.".into())
    } else {
        Ok(())
    }
}

pub(super) enum Writer {
    Delimited(Box<csv::Writer<Vec<u8>>>),
    Json { keys: Vec<String>, text: String },
    Sql(String),
}
fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
impl Writer {
    pub(super) fn new(format: Format, table: &str, names: &[String]) -> Result<Self, String> {
        Ok(match format {
            Format::Csv | Format::Tsv => {
                let mut writer = csv::WriterBuilder::new()
                    .delimiter(if format == Format::Csv { b',' } else { b'\t' })
                    .from_writer(Vec::new());
                writer.write_record(names).map_err(|e| e.to_string())?;
                Self::Delimited(Box::new(writer))
            }
            Format::Json => {
                let keys = names
                    .iter()
                    .map(serde_json::to_string)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?;
                Self::Json {
                    keys,
                    text: String::from("[\n"),
                }
            }
            Format::Sql => {
                let columns = names
                    .iter()
                    .map(|s| quote(s))
                    .collect::<Vec<_>>()
                    .join(", ");
                Self::Sql(format!("INSERT INTO {} ({columns}) VALUES\n", quote(table)))
            }
        })
    }
    pub(super) fn push(&mut self, first: bool, values: &[Cell]) -> Result<(), String> {
        let bytes = match self {
            Self::Delimited(w) => {
                w.write_record(values.iter().map(|c| c.display("")))
                    .map_err(|e| e.to_string())?;
                w.get_ref().len()
            }
            Self::Json { keys, text } => {
                if !first {
                    text.push_str(",\n");
                }
                text.push_str("  {");
                for (i, (k, v)) in keys.iter().zip(values).enumerate() {
                    if i > 0 {
                        text.push_str(", ");
                    }
                    text.push_str(k);
                    text.push_str(": ");
                    match v {
                        Cell::Text(s) => {
                            text.push_str(&serde_json::to_string(s).map_err(|e| e.to_string())?)
                        }
                        other => text.push_str(other.display("null")),
                    }
                }
                text.push('}');
                text.len()
            }
            Self::Sql(text) => {
                if !first {
                    text.push_str(",\n");
                }
                text.push_str("  (");
                for (i, v) in values.iter().enumerate() {
                    if i > 0 {
                        text.push_str(", ");
                    }
                    match v {
                        Cell::Text(s) => {
                            text.push('\'');
                            text.push_str(&s.replace('\'', "''"));
                            text.push('\'');
                        }
                        other => text.push_str(other.display("NULL")),
                    }
                }
                text.push(')');
                text.len()
            }
        };
        check_size(bytes)
    }
    pub(super) fn finish(self) -> Result<String, String> {
        let text = match self {
            Self::Delimited(w) => String::from_utf8(w.into_inner().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?,
            Self::Json { mut text, .. } => {
                text.push_str("\n]\n");
                text
            }
            Self::Sql(mut text) => {
                text.push_str(";\n");
                text
            }
        };
        check_size(text.len())?;
        Ok(text)
    }
}
