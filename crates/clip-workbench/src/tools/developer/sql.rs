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
    table: Option<view::Table>,
    raw: bool,
    dirty: bool,
}
impl Default for Sql {
    fn default() -> Self {
        Self {
            data: String::new(),
            query: DEFAULT_QUERY.into(),
            job: None,
            result: Ok(String::new()),
            table: None,
            raw: false,
            dirty: false,
        }
    }
}
const DEFAULT_QUERY: &str = "SELECT * FROM data LIMIT 100";
const DATA: &str = "region,units\nEast,15\nWest,12\nEast,22\nNorth,31";
const QUERY: &str =
    "SELECT region, sum(units) AS total\nFROM data GROUP BY region\nORDER BY total DESC";
impl Sql {
    pub(super) fn cancel(&mut self) {
        if self.job.take().is_some() {
            self.dirty = true;
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, hand: Option<&str>) {
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            self.result = result.map_err(|e| e.to_string()).and_then(|r| r);
            self.table = self
                .result
                .as_ref()
                .ok()
                .and_then(|s| view::Table::read(s, b'\t').ok());
        }
        let mut start = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        ui.columns(2, |cols| {
            let [l, r] = cols else { return };
            heading(l, "Table · data", |ui| {
                self.dirty |= view::left_hand(ui, hand, &mut self.data, 1_000_000);
                self.dirty |= view::clear_text(ui, &mut self.data);
                ui.weak("CSV or TSV with headers");
            });
            self.dirty |= editor(
                l,
                &mut self.data,
                l.available_height() * 0.41,
                "Paste rows here or query without a table",
            );
            let needs_table = self.data.trim().is_empty() && self.query.trim() == DEFAULT_QUERY;
            heading(l, "SQL", |ui| {
                start |= primary(
                    ui,
                    "Run query",
                    self.job.is_none() && !needs_table && !self.query.trim().is_empty(),
                );
                self.dirty |= view::clear_text(ui, &mut self.query);
                ui.weak("Ctrl + Enter");
            });
            self.dirty |= editor(l, &mut self.query, l.available_height(), "SELECT …");
            if self.job.is_some() {
                r.ctx().request_repaint_after(Duration::from_millis(32));
                r.spinner();
                if r.button("Cancel query").clicked() {
                    self.cancel();
                }
            } else if needs_table {
                start = false;
                transform::reference(r, "Group rows by region", DATA, QUERY);
            } else {
                self.results(r);
            }
        });
        if start && self.job.is_none() && !self.query.trim().is_empty() {
            let (data, sql) = (self.data.clone(), self.query.clone());
            self.job = Some(Task::start_unbounded(
                BackgroundJobs::global(),
                move |cancel| run(&data, &sql, cancel).map_err(|e| e.to_string()),
            ));
            self.dirty = false;
            ui.ctx().request_repaint();
        }
    }
    fn results(&mut self, ui: &mut Ui) {
        if self.dirty {
            ui.weak("Run the query to update results");
        }
        match &self.result {
            Ok(s) if !s.is_empty() => {
                let count = self.table.as_ref().map_or(0, |t| t.rows.len());
                heading(ui, &format!("{count} rows"), |ui| {
                    copy(ui, "Copy TSV", s);
                    ui.selectable_value(&mut self.raw, true, "Text");
                    ui.selectable_value(&mut self.raw, false, "Grid");
                });
                if let Some(table) = &self.table
                    && !self.raw
                {
                    table.show(ui);
                } else {
                    code(ui, s, ui.available_height());
                }
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            _ => {}
        }
    }
}
fn run(data: &str, sql: &str, cancel: &AtomicBool) -> SqlResult<String> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF;")?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 1_048_576)?;
    db.set_limit(Limit::SQLITE_LIMIT_COLUMN, 128)?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    db.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 128)?;
    let deadline = Instant::now() + Duration::from_secs(1);
    db.progress_handler(500, Some(move || Instant::now() >= deadline))?;
    if !data.trim().is_empty() {
        load(&mut db, data, cancel, deadline)?;
    }
    restrict(&mut db)?;
    query(&db, sql)
}
type SqlResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn load(db: &mut Connection, data: &str, cancel: &AtomicBool, deadline: Instant) -> SqlResult<()> {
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
        if cancel.load(std::sync::atomic::Ordering::Relaxed) || Instant::now() >= deadline {
            return Err("CSV import cancelled or timed out".into());
        }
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
    let cancel = AtomicBool::new(false);
    assert!(run("x\n1", "SELECT * FROM data", &AtomicBool::new(true)).is_err());
    assert_eq!(
        run("x,y\n1,4\n2,5", "SELECT sum(y) AS total FROM data", &cancel).unwrap(),
        "total\n9\n"
    );
    assert!(run("", "ATTACH ':memory:' AS other", &cancel).is_err());
}
