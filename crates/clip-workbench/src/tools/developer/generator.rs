use super::*;
use rand::{Rng, SeedableRng, rngs::StdRng};

#[derive(Clone, PartialEq)]
struct Config {
    count: usize,
    first: i64,
    step: i64,
    kind: usize,
    seed: u32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            count: 20,
            first: 1,
            step: 1,
            kind: 0,
            seed: 42,
        }
    }
}
#[derive(Default)]
pub(super) struct Generator {
    settings: Config,
    last: Option<Config>,
    undo: egui::util::undoer::Undoer<Config>,
    result: String,
    preview: Option<view::Table>,
    raw: bool,
}
impl Generator {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let cfg = &mut self.settings;
        ui.horizontal_wrapped(|ui| {
            controls(
                ui,
                &mut cfg.kind,
                &["CSV", "JSON", "Sequence", "Random numbers", "Lorem ipsum"],
            );
            ui.separator();
            super::super::history(ui, &mut self.undo, cfg);
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(if cfg.kind == 4 { "Paragraphs" } else { "Rows" });
            ui.add(egui::DragValue::new(&mut cfg.count).range(1..=5000));
            if cfg.kind < 3 {
                ui.label("Start");
                ui.add(egui::DragValue::new(&mut cfg.first));
                ui.label("Step");
                ui.add(egui::DragValue::new(&mut cfg.step));
            }
            if matches!(cfg.kind, 0 | 1 | 3) {
                ui.label("Seed");
                ui.add(egui::DragValue::new(&mut cfg.seed))
                    .on_hover_text("Reuse a seed to reproduce these values");
                if ui.button("Shuffle").clicked() {
                    cfg.seed = rand::random();
                }
            }
        });
        if self.last.as_ref() != Some(cfg) {
            self.result = cfg.generate();
            self.preview = (cfg.kind == 0)
                .then(|| view::Table::read(&self.result, b',').ok())
                .flatten();
            self.last = Some(cfg.clone());
        }
        ui.horizontal_wrapped(|ui| {
            if self.preview.is_some() {
                ui.selectable_value(&mut self.raw, false, "Table");
                ui.selectable_value(&mut self.raw, true, "Text");
            }
            ui.weak(format!("{} bytes", self.result.len()));
            copy(
                ui,
                match cfg.kind {
                    0 => "Copy CSV",
                    1 => "Copy JSON",
                    _ => "Copy output",
                },
                &self.result,
            );
        });
        if let Some(table) = &self.preview
            && !self.raw
        {
            table.show(ui);
        } else {
            code(ui, &self.result, ui.available_height());
        }
    }
}
impl Config {
    fn generate(&self) -> String {
        let mut rng = StdRng::seed_from_u64(self.seed.into());
        let mut rows = Vec::with_capacity(self.count + 1);
        if self.kind == 0 {
            rows.push("id,name,email,score".into());
        }
        for i in 0..self.count {
            let id = i128::from(self.first) + i128::from(self.step) * i as i128;
            let row=match self.kind{
 0|1=>{
 let score=rng.random_range(0..100);
 let name=format!("{} {}",["Ali","Bea","Jin","Kai","Tess"][rng.random_range(0..5)],["Chen","Patel","Jones","Diaz"][rng.random_range(0..4)]);
 if self.kind==0{format!("{id},{name},user{id}@example.org,{score}")}else{format!(r#"  {{"id":{id},"name":"{name}","email":"user{id}@example.org","score":{score}}}"#)}
 }
 2=>id.to_string(),3=>rng.random::<f64>().to_string(),
 _=>"Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed posuere urna vel justo pretium, ac tempus ligula consequat.".into(),
 };
            rows.push(row);
        }
        if self.kind == 1 {
            format!("[\n{}\n]", rows.join(",\n"))
        } else if self.kind == 4 {
            rows.join("\n\n")
        } else {
            rows.join("\n")
        }
    }
}
#[test]
fn seeded_records_agree_across_formats() {
    let mut cfg = Config::default();
    let csv = view::Table::read(&cfg.generate(), b',').unwrap();
    cfg.kind = 1;
    let json: serde_json::Value = serde_json::from_str(&cfg.generate()).unwrap();
    assert_eq!(json[8]["name"], csv.rows[8][1]);
    assert_eq!(cfg.generate(), cfg.generate());
}
