use super::*;
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use rusqlite::{
    Connection,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::ValueRef,
};
use std::time::{Duration, Instant};

pub(super) struct Sql {
    data: String,
    query: String,
    job: Option<Task<Result<String>>>,
    result: Result<String>,
}
impl Default for Sql {
    fn default() -> Self {
        Self {
            data: String::new(),
            query: "SELECT * FROM data LIMIT 100".into(),
            job: None,
            result: Ok(String::new()),
        }
    }
}
impl Sql {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            let [l, r] = cols else {
                return;
            };
            l.strong("Table · data");
            l.weak("CSV or TSV with column names in the first row");
            editor(
                l,
                &mut self.data,
                l.available_height() * 0.42,
                "Paste a table",
            );
            l.horizontal(|ui| {
                ui.strong("SQLite");
                if ui
                    .add_enabled(self.job.is_none(), egui::Button::new("Run query"))
                    .clicked()
                {
                    let (data, sql) = (self.data.clone(), self.query.clone());
                    self.job = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                        run(&data, &sql).map_err(|e| e.to_string())
                    }));
                }
                if self.job.is_some() {
                    ui.spinner();
                }
            });
            l.push_id("query", |ui| {
                editor(ui, &mut self.query, ui.available_height(), "SELECT…")
            });
            if let Some(result) = self.job.as_ref().and_then(Task::poll) {
                self.job = None;
                self.result = result.map_err(|e| e.to_string()).and_then(|r| r);
            }
            if self.job.is_some() {
                r.ctx().request_repaint_after(Duration::from_millis(32));
            }
            match &self.result {
                Ok(s) => output(r, "Result · TSV", s),
                Err(e) => {
                    r.colored_label(r.visuals().error_fg_color, e);
                }
            }
        });
    }
}
fn run(data: &str, sql: &str) -> SqlResult<String> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF;")?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 1_048_576)?;
    db.set_limit(Limit::SQLITE_LIMIT_COLUMN, 128)?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    db.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 128)?;
    if !data.trim().is_empty() {
        load(&mut db, data)?;
    }
    restrict(&mut db)?;
    query(&db, sql)
}
type SqlResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn load(db: &mut Connection, data: &str) -> SqlResult<()> {
    let sep = if data.lines().next().unwrap_or("").contains('\t') {
        b'\t'
    } else {
        b','
    };
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(sep)
        .from_reader(data.as_bytes());
    let headers = reader.headers()?;
    if headers.len() > 128 {
        return Err("Use at most 128 columns".into());
    }
    let columns = headers
        .iter()
        .map(|h| format!("\"{}\" NUMERIC", h.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(",");
    let tx = db.transaction()?;
    tx.execute(&format!("CREATE TABLE data ({columns})"), [])?;
    let mut insert = tx.prepare(&format!(
        "INSERT INTO data VALUES ({})",
        vec!["?"; headers.len()].join(",")
    ))?;
    for record in reader.records() {
        let record = record?;
        insert.execute(rusqlite::params_from_iter(record.iter()))?;
    }
    drop(insert);
    tx.commit()?;
    Ok(())
}
fn restrict(db: &mut Connection) -> SqlResult<()> {
    db.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
        AuthAction::Select | AuthAction::Read { .. } | AuthAction::Recursive => {
            Authorization::Allow
        }
        AuthAction::Function { function_name }
            if !function_name.eq_ignore_ascii_case("load_extension") =>
        {
            Authorization::Allow
        }
        _ => Authorization::Deny,
    }))?;
    let start = Instant::now();
    db.progress_handler(500, Some(move || start.elapsed() > Duration::from_secs(1)))?;
    Ok(())
}
fn query(db: &Connection, sql: &str) -> SqlResult<String> {
    let mut stmt = db.prepare(sql)?;
    let n = stmt.column_count();
    let mut w = csv::WriterBuilder::new()
        .delimiter(b'\t')
        .from_writer(Vec::new());
    w.write_record(stmt.column_names())?;
    let mut rows = stmt.query([])?;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        count += 1;
        if count > 5000 || w.get_ref().len() > 2_000_000 {
            return Err("Result too large. Add LIMIT or select fewer columns.".into());
        }
        for i in 0..n {
            w.write_field(display_value(row.get_ref(i)?))?;
        }
        w.write_record(None::<&[u8]>)?;
    }
    Ok(String::from_utf8(w.into_inner()?)?)
}
fn display_value(v: ValueRef<'_>) -> String {
    match v {
        ValueRef::Null => "NULL".to_string(),
        ValueRef::Integer(x) => x.to_string(),
        ValueRef::Real(x) => x.to_string(),
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        ValueRef::Blob(b) => format!("{} bytes", b.len()),
    }
}
#[test]
fn sandbox_aggregates_pasted_rows_only() {
    assert_eq!(
        run("x,y\n1,4\n2,5", "SELECT sum(y) AS total FROM data").unwrap(),
        "total\n9\n"
    );
    assert!(run("", "ATTACH ':memory:' AS other").is_err());
}
