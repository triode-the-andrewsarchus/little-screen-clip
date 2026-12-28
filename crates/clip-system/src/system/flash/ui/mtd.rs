use super::*;

const SIZES: &[(&str, &str)] = &[
    ("size", "Capacity"),
    ("erasesize", "Major erase size"),
    ("writesize", "Write size"),
    ("numeraseregions", "Erase regions"),
    ("oobsize", "OOB size"),
    ("oobavail", "Available OOB"),
];
const COUNTERS: &[(&str, &str)] = &[
    ("ecc_failures", "ECC failures"),
    ("bad_blocks", "Bad blocks"),
    ("corrected_bits", "Corrected bits"),
    ("bbt_blocks", "Reserved BBT"),
];
const ECC: &[(&str, &str)] = &[
    ("ecc_strength", "ECC strength (bits)"),
    ("ecc_step_size", "ECC step size"),
];
const READ_ONLY: &str = "Read-only flash access interface";
const CAPABILITY: &str = "Kernel flash write capability";

impl<'a> Fields<'a> {
    fn current_mtd(self, storage: &Storage) -> bool {
        storage.layout == Layout::Flash
            && !storage.retained
            && self.root.starts_with(&storage.disk)
            && crate::system::buses::numbered(self.id, "mtd")
    }

    fn read_only_alias(self) -> bool {
        self.doc
            .observed_fact(READ_ONLY)
            .is_some_and(|f| f.observed_generation == Some(self.doc.generation))
    }

    fn capability(self) -> Option<&'a str> {
        let fact = self.doc.observed_fact(CAPABILITY).filter(|f| {
            f.source == self.root.join("flags")
                && f.observed_generation == Some(self.doc.generation)
        })?;
        // Keep the kernel's flag separate from its interface-policy caveat.
        fact.value.as_deref()?.split(';').next()
    }

    fn erase_unit(self) -> Option<Geometry> {
        let erase = self.count("erasesize")?;
        let write = self.count("writesize")?;
        if erase == 0 || write == 0 || !erase.is_multiple_of(write) {
            return None;
        }
        Geometry::new(erase / write, write)
    }

    pub(super) fn mtd_headline(self, storage: &Storage) -> Option<String> {
        if !self.current_mtd(storage) {
            return None;
        }
        let mut pieces = vec![self.title()];
        if self.read_only_alias() {
            pieces.insert(0, "Read-only interface".into());
        }
        if let Some(size) = self.value("size") {
            pieces.push(size.into());
        }
        if !storage.partitions.is_empty() {
            pieces.push(format!("Partitions observed  {}", storage.partitions.len()));
        }
        Some(pieces.join(" · "))
    }

    pub(super) fn mtd_strip(
        self,
        ui: &mut Ui,
        rect: Rect,
        storage: &Storage,
        c: WorkbenchColors,
    ) -> bool {
        if !self.current_mtd(storage) {
            return false;
        }
        let labels = [&SIZES[1..3], COUNTERS, ECC, &SIZES[3..]].concat();
        let mut readings = self.cells(&labels, c);
        if let Some(flag) = self.capability() {
            readings.push(("Kernel write flag", flag.into(), c.text_primary));
        }
        if readings.is_empty() {
            return false;
        }
        draw_fields(ui, rect, &readings, c);
        true
    }
}

/// The range map keeps its full width on narrow rows and for dense inventories.
pub(in crate::system) fn partition_strip(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    storage: &Storage,
    c: WorkbenchColors,
) -> Rect {
    if storage.layout != Layout::Flash {
        return rect;
    }
    let Some(fields) = Fields::selected(doc) else {
        return rect;
    };
    let minimum = (storage.partitions.len() as f32 * 96.)
        .max(rect.width() * 0.48)
        .max(215.);
    let width = ((rect.width() - minimum - 10.) / 145.).floor().min(4.) * 145.;
    if width < 145. {
        return rect;
    }
    let (mut track, detail) = rect.split_left_right_at_fraction(1. - width / rect.width());
    if fields.mtd_strip(ui, detail, storage, c) {
        track.max.x -= 10.;
        track
    } else {
        rect
    }
}

pub(in crate::system) fn mtd_inspector(
    ui: &mut Ui,
    doc: &Document,
    storage: &Storage,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(fields) = Fields::selected(doc).filter(|f| f.current_mtd(storage)) else {
        return false;
    };
    let mut geometry = fields.rows(SIZES);
    let counters = fields.rows(COUNTERS);
    let correction = fields.rows(ECC);
    let total = geometry.len() + counters.len() + correction.len();
    if total == 0 && fields.capability().is_none() {
        return false;
    }
    let separate_counters = total > 4 && total > geometry.len();
    if !separate_counters {
        geometry.extend_from_slice(&counters);
        geometry.extend_from_slice(&correction);
    }
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading(fields.title());
            if fields.read_only_alias() && ui.small_button("Read-only interface").clicked() {
                focus.query = READ_ONLY.into();
            }
            if let Some(flag) = fields.capability() {
                if ui.small_button("Kernel write flag").clicked() {
                    focus.query = CAPABILITY.into();
                }
                ui.label(flag);
                if flag == "Writable" {
                    ui.weak("Interface permissions and locks still apply.");
                }
            }
        });
        visual::metrics(ui, c, focus, &geometry);
        if let Some(unit) = fields.erase_unit() {
            unit.diagram(ui, c, "Write units per major erase");
        }
        if separate_counters {
            ui.separator();
            ui.strong("Error correction and block counters");
            visual::metrics(ui, c, focus, &counters);
            visual::metrics(ui, c, focus, &correction);
        }
        if !counters.is_empty() {
            ui.weak("Counts are kernel totals for this flash object. No blocks were scanned.");
        }
        for r in doc
            .relations
            .iter()
            .filter(|r| r.label == "Associated UBI device")
        {
            let device = r.target.file_name().unwrap_or_default().to_string_lossy();
            focus.link(
                ui,
                doc,
                &r.target,
                &format!("Associated UBI device · {device}"),
            );
        }
    });
    ui.add_space(4.);
    true
}
