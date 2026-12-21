//! Fuzzy navigation across the Earth map, sky, local features and Solar System.
mod sight;

pub(super) use sight::Sight;

use super::{sky, solar};
use crate::icons::Icon;
use clip_geography::sky::{catalog::Star, gaia::Source};
use clip_search::name_match::navigation_rank;
use little_clip_core::geography::Document;
use little_clip_core::geography::places::{PLACES, Place, PlaceKind};
use little_clip_core::{BackgroundJobs, JobError, jobs::task::Task};
use serde::de::DeserializeOwned;
use std::{
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) fn place_zoom(kind: PlaceKind) -> f64 {
    match kind {
        PlaceKind::City => 104.0,
        PlaceKind::Country => 5.5,
        PlaceKind::Region => 18.0,
    }
}

fn place_style(kind: PlaceKind) -> (&'static str, Icon) {
    match kind {
        PlaceKind::City => ("City", Icon::Pin),
        PlaceKind::Country => ("Country", Icon::Map),
        PlaceKind::Region => ("Region", Icon::Layers),
    }
}

type Direction = [f32; 3];
type NamedStar = (String, u32, f32, Direction);
type Constellation = (String, String, Direction, Vec<[Direction; 2]>);

fn read_catalog<T: DeserializeOwned>(compressed: &[u8]) -> Vec<T> {
    let decoder = zstd::stream::read::Decoder::new(compressed).expect("bundled search data");
    serde_json::from_reader(decoder).expect("valid bundled search catalog")
}

static NAMED_STARS: LazyLock<Vec<NamedStar>> =
    LazyLock::new(|| read_catalog(include_bytes!("finder/stars.json.zst")));
static CONSTELLATIONS: LazyLock<Vec<Constellation>> =
    LazyLock::new(|| read_catalog(include_bytes!("finder/constellations.json.zst")));

#[derive(Clone)]
pub(super) enum Target {
    Body(solar::Id),
    Place(PlaceKind, [f64; 2]),
    Star(Direction),
    CatalogStar(Arc<Star>),
    DeepSky(Arc<sky::deep_sky::Object>),
    Region(Direction, f32),
    SmallBody(usize),
    Mission(&'static solar::missions::Mission),
    Constellation(usize),
    Feature(usize),
}

#[derive(Clone)]
pub(super) struct Hit {
    pub label: Arc<str>,
    context: Arc<str>,
    icon: Icon,
    pub target: Target,
}

type Rank = (u8, usize);
type Ranked = (Rank, u32, Hit);

#[derive(Default)]
pub(super) struct Catalogs {
    pub sky: Option<Arc<sky::Assets>>,
    pub small: Option<Arc<solar::SmallCatalog>>,
    pub gaia: Option<Arc<[Source]>>,
}

impl Catalogs {
    fn key(&self, query: &str) -> [usize; 3] {
        [
            self.sky.as_ref().map_or(0, |data| Arc::as_ptr(data).addr()),
            self.small
                .as_ref()
                .map_or(0, |data| Arc::as_ptr(data).addr()),
            gaia_id(query)
                .and(self.gaia.as_deref())
                .map_or(0, |data| data.as_ptr().addr()),
        ]
    }
}

fn scored(
    query: &str,
    label: &str,
    aliases: impl IntoIterator<Item = impl AsRef<str>>,
) -> Option<Rank> {
    let primary = navigation_rank(label, query);
    let additional = aliases
        .into_iter()
        .filter_map(|alias| {
            let alias = alias.as_ref();
            (!alias.is_empty())
                .then(|| navigation_rank(alias, query))
                .flatten()
        })
        .min();
    primary.into_iter().chain(additional).min()
}

fn body_kind(kind: solar::Kind) -> (&'static str, Icon) {
    match kind {
        solar::Kind::Star => ("Star", Icon::Star),
        solar::Kind::Planet => ("Planet", Icon::ShapeCircle),
        solar::Kind::DwarfPlanet => ("Dwarf planet", Icon::ShapeDiamond),
        solar::Kind::Moon => ("Moon", Icon::Contrast),
    }
}

fn ranked_hit(
    rank: Rank,
    priority: u32,
    name: &str,
    context: &str,
    icon: Icon,
    target: Target,
) -> Ranked {
    (
        rank,
        priority,
        Hit {
            label: Arc::from(name),
            context: Arc::from(context),
            icon,
            target,
        },
    )
}

// Orient the nearby volume from the Galactic pole, Laniakea from
// the supergalactic pole and the web obliquely across the SDSS footprint.
fn collect_regions(query: &str, volume: &sky::cosmos::Volume, ranked: &mut Vec<Ranked>) {
    for (name, aliases, outward, radius, installed) in [
        (
            "Local Group",
            "Nearby galaxies",
            sky::cosmos::GALACTIC[2],
            3.4e6,
            volume.disk.is_some(),
        ),
        (
            "Laniakea",
            "Laniakea Supercluster",
            [0.228875, -0.935046, 0.270751],
            155e6,
            !volume.web.is_empty(),
        ),
        (
            "Cosmic web",
            "Galactic filaments / Galaxy filaments / Sloan / SDSS",
            [0.07, 0.06, -0.996],
            545e6,
            !volume.web.is_empty(),
        ),
    ] {
        if installed && let Some(rank) = scored(query, name, aliases.split(" / ")) {
            ranked.push(ranked_hit(
                rank,
                0,
                name,
                "3D survey",
                Icon::NodeTree,
                Target::Region(outward, radius),
            ));
        }
    }
}

pub(super) fn search(
    query: &str,
    catalog: Option<&sky::catalog::Catalog>,
    small: Option<&solar::SmallCatalog>,
    gaia: Option<&[Source]>,
    features: &[Arc<str>],
    cancel: &AtomicBool,
) -> Vec<Hit> {
    let mut ranked: Vec<_> = solar::bodies()
        .iter()
        .filter_map(|body| rank_body(query, body))
        .collect();
    ranked.extend(solar::missions::MISSIONS.iter().filter_map(|mission| {
        let rank = scored(
            query,
            mission.name,
            mission.aliases.iter().copied().chain(["Spacecraft"]),
        )?;
        Some(ranked_hit(
            rank,
            0,
            mission.name,
            "Spacecraft · 3D model",
            Icon::NodeTree,
            Target::Mission(mission),
        ))
    }));
    ranked.extend(
        PLACES
            .iter()
            .take_while(|_| !cancel.load(Ordering::Relaxed))
            .filter_map(|place| rank_place(query, place)),
    );
    ranked.extend(CONSTELLATIONS.iter().enumerate().filter_map(
        |(index, (name, aliases, _, _))| {
            let rank = scored(query, name, aliases.split(" / "))?;
            Some(ranked_hit(
                rank,
                0,
                name,
                "Constellation",
                Icon::NodeTree,
                Target::Constellation(index),
            ))
        },
    ));
    if let Some(catalog) = catalog {
        collect_regions(query, &catalog.deep.volume, &mut ranked);
        ranked.extend(catalog.deep.objects.iter().filter_map(|object| {
            let aliases = object
                .names
                .iter()
                .skip(1)
                .map(String::as_str)
                .chain([object.kind.as_str()]);
            let rank = scored(query, &object.names[0], aliases)?;
            Some(ranked_hit(
                rank,
                0,
                &object.names[0],
                &object.kind,
                Icon::NodeTree,
                Target::DeepSky(Arc::clone(object)),
            ))
        }));
    }
    collect_systems(query, catalog, &mut ranked);
    collect_stars(
        query,
        catalog.into_iter().flat_map(sky::catalog::Catalog::stars),
        cancel,
        &mut ranked,
    );
    if let Some(star) = gaia_id(query)
        .and_then(|id| gaia?.iter().find(|source| source.source_id == id))
        .copied()
        .map(Source::star)
    {
        ranked.push(ranked_star((0, 0), star));
    }
    if let Some(small) = small {
        ranked.extend(
            small
                .known()
                .enumerate()
                .take_while(|_| !cancel.load(Ordering::Relaxed))
                .filter_map(|(index, body)| {
                    let rank = scored(query, &body.name, [&body.designation])?;
                    Some(ranked_hit(
                        rank,
                        1,
                        &body.name,
                        body.population.label(),
                        Icon::ShapeDiamond,
                        Target::SmallBody(index),
                    ))
                }),
        );
    }
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    ranked.extend(features.iter().enumerate().filter_map(|(index, name)| {
        let rank = navigation_rank(name, query)?;
        Some(ranked_hit(
            rank,
            0,
            name,
            "Open file feature",
            Icon::Map,
            Target::Feature(index),
        ))
    }));
    ranked.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.label.cmp(&b.2.label))
            .then_with(|| a.2.context.cmp(&b.2.context))
    });
    ranked.into_iter().map(|(_, _, hit)| hit).collect()
}

fn rank_body(query: &str, body: &solar::Body) -> Option<Ranked> {
    let alias = match body.id {
        solar::SUN => "Sol",
        solar::MOON => "Luna",
        -1 => "Hiiaka",
        -4 => "MK 2",
        2_090_482 => "2004 DW",
        2_050_000 => "2002 LM60",
        2_225_088 => "2007 OR10",
        2_090_377 => "2003 VB12",
        _ => "",
    };
    let number = body.minor_planet_number().map(|n| n.to_string());
    let rank = scored(
        query,
        body.name,
        [alias, number.as_deref().unwrap_or_default()],
    )?;
    let (kind, icon) = if body.dwarf_candidate {
        ("Dwarf planet candidate", Icon::ShapeDiamond)
    } else {
        body_kind(body.kind())
    };
    let parent = body
        .parent
        .filter(|&id| id != solar::SUN)
        .and_then(solar::body);
    let context = parent.map_or_else(
        || kind.to_owned(),
        |parent| format!("{kind} of {}", parent.name),
    );
    Some(ranked_hit(
        rank,
        0,
        body.name,
        &context,
        icon,
        Target::Body(body.id),
    ))
}

fn rank_place(
    query: &str,
    (kind, name, locality, alias, coordinates, population): &Place,
) -> Option<Ranked> {
    let rank = scored(query, name, [alias.as_str()]).or_else(|| {
        // Also support a typed qualifier, for example “Lincoln Nebraska”.
        let (name_part, locality_part) = query.split_once(' ')?;
        let name_rank = navigation_rank(name, name_part)?;
        let locality_rank = navigation_rank(locality, locality_part.trim())?;
        Some((
            name_rank.0.max(locality_rank.0) + 1,
            name_rank.1 + locality_rank.1,
        ))
    })?;
    let (kind_label, icon) = place_style(*kind);
    let context = if locality.is_empty() {
        kind_label.to_owned()
    } else {
        format!("{kind_label} · {locality}")
    };
    Some(ranked_hit(
        rank,
        u32::MAX - *population as u32,
        name,
        &context,
        icon,
        Target::Place(*kind, *coordinates),
    ))
}

fn collect_systems(query: &str, catalog: Option<&sky::catalog::Catalog>, ranked: &mut Vec<Ranked>) {
    let downloaded = catalog.into_iter().flat_map(|c| &c.systems);
    for system in sky::stellar::FEATURED.iter().chain(downloaded) {
        let aliases = system
            .aliases
            .iter()
            .map(String::as_str)
            .chain([system.category.as_str()]);
        let group = scored(query, &system.name, aliases);
        if let Some(rank) = group {
            let mut hit = ranked_star(rank, system.target(None));
            hit.1 = 0;
            hit.2.context = system.category.as_str().into();
            ranked.push(hit);
        }
        if system.bodies.len() == 1 {
            continue;
        }
        for (i, body) in system.bodies.iter().enumerate() {
            let alias = system
                .aliases
                .first()
                .filter(|_| body.kind == sky::stellar::Kind::Planet)
                .and_then(|a| {
                    body.name
                        .strip_prefix(&system.name)
                        .map(|suffix| format!("{a}{suffix}"))
                });
            if let Some(rank) = scored(query, &body.name, alias.as_deref())
                .into_iter()
                .chain(group)
                .min()
            {
                let mut hit = ranked_star(rank, system.target(Some(i)));
                // Match a planet before a stellar component with a case-only
                // distinction, e.g. Kepler-16 b versus Kepler-16 B.
                hit.1 = if body.kind == sky::stellar::Kind::Planet
                    && body.name.eq_ignore_ascii_case(query)
                {
                    0
                } else {
                    i as u32 + 1
                };
                hit.2.context = system.name.as_str().into();
                ranked.push(hit);
            }
        }
    }
}

fn collect_pairs(query: &str, ranked: &mut Vec<Ranked>) {
    for pair in sky::binary::PAIRS {
        let group = scored(query, pair.name, pair.aliases.iter().copied());
        for (order, member) in [None, Some(0), Some(1)].into_iter().enumerate() {
            let star = pair.star(member);
            let exact = member.and_then(|i| {
                let suffix = ["a", "b"][i];
                let aliases = pair
                    .aliases
                    .iter()
                    .map(|s| format!("{s} {suffix}"))
                    .chain(star.hip.map(|id| format!("HIP {id}")));
                scored(query, &star.name, aliases)
            });
            let Some(rank) = group.into_iter().chain(exact).min() else {
                continue;
            };
            let mut hit = ranked_star(rank, star);
            hit.1 = order as u32;
            hit.2.context = member
                .map_or("Binary system", |i| pair.components[i].class)
                .into();
            ranked.push(hit);
        }
    }
}

fn named_hits(query: &str, ranked: &mut Vec<Ranked>) -> std::collections::HashMap<u32, Ranked> {
    let mut named = std::collections::HashMap::new();
    for (name, hip, magnitude, direction) in NAMED_STARS.iter() {
        if sky::binary::by_hip(*hip).is_some() {
            continue;
        }
        if let Some(rank) = scored(query, name, [format!("HIP {hip}")]) {
            let hit = ranked_hit(
                rank,
                star_priority(*magnitude),
                name,
                "Star",
                Icon::Star,
                Target::Star(*direction),
            );
            if *hip == 0 {
                ranked.push(hit);
            } else {
                named.insert(*hip, hit);
            }
        }
    }
    named
}

fn collect_stars<'a>(
    query: &str,
    stars: impl Iterator<Item = &'a Star>,
    cancel: &AtomicBool,
    ranked: &mut Vec<Ranked>,
) {
    collect_pairs(query, ranked);
    let requested_gaia = gaia_id(query);
    let mut named = named_hits(query, ranked);
    let hip = query
        .strip_prefix("hip ")
        .and_then(|id| id.trim().parse().ok());
    let hr = query
        .strip_prefix("hr ")
        .and_then(|id| id.trim().parse().ok());
    ranked.extend(
        stars
            .take_while(|_| !cancel.load(Ordering::Relaxed))
            .filter_map(|star| {
                if let Some(id) = star.gaia_id.filter(|_| star.hip.is_none()) {
                    return (requested_gaia == Some(id)).then(|| ranked_star((0, 0), star.clone()));
                }
                if star.hip.and_then(sky::binary::by_hip).is_some()
                    && (hr.is_none() || star.hr != hr)
                {
                    return None;
                }
                let alias = star.hip.and_then(|id| named.remove(&id));
                let exact_id =
                    (hip.is_some() && star.hip == hip) || (hr.is_some() && star.hr == hr);
                let rank = navigation_rank(&star.name, query)
                    .into_iter()
                    .chain(alias.as_ref().map(|hit| hit.0))
                    .chain(
                        (star.hip == Some(3419))
                            .then(|| navigation_rank("Beta Ceti", query))
                            .flatten(),
                    )
                    .chain(exact_id.then_some((0, 0)))
                    .min()?;
                let mut result = ranked_star(rank, star.clone());
                if let Some((_, _, alias)) = alias {
                    result.2.label = alias.label;
                }
                Some(result)
            }),
    );
    ranked.extend(named.into_values());
}

fn ranked_star(rank: Rank, star: Star) -> Ranked {
    let star = Arc::new(star);
    ranked_hit(
        rank,
        star_priority(star.magnitude),
        &star.name,
        "Star",
        Icon::Star,
        Target::CatalogStar(Arc::clone(&star)),
    )
}

fn gaia_id(query: &str) -> Option<u64> {
    query
        .strip_prefix("gaia dr3 ")
        .unwrap_or(query)
        .trim()
        .parse()
        .ok()
}

fn star_priority(magnitude: f32) -> u32 {
    ((magnitude + 2.0) * 100.0) as u32
}

#[derive(Default)]
pub(super) struct Finder {
    pub open: bool,
    request_focus: bool,
    query: String,
    requested: Option<(String, [usize; 3])>,
    features: Option<Arc<[Arc<str>]>>,
    job: Option<Task<Vec<Hit>>>,
    hits: Vec<Hit>,
    cursor: usize,
    select_when_ready: bool,
}

impl Finder {
    pub fn open(&mut self) {
        self.open = true;
        self.request_focus = true;
    }

    pub fn shortcut(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
            self.open();
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        document: &Document,
        catalogs: Catalogs,
    ) -> Option<Hit> {
        let field_id = ui.make_persistent_id("geography-find-query");
        self.poll(ui.ctx());
        let focused = ui.memory(|memory| memory.has_focus(field_id));
        if focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close();
            return None;
        }
        // The text widget consumes Enter and arrows itself. Handle result
        // navigation while the field still owns focus.
        let navigated = focused.then(|| self.move_cursor(ui));
        let field = self.query_controls(ui, field_id);
        if !self.open {
            return None;
        }
        let started = self.update_query(document, catalogs);
        if matches!(navigated, Some(CursorAction::Select)) {
            self.select_when_ready = self.job.is_some();
        }
        if (matches!(navigated, Some(CursorAction::Select)) || self.select_when_ready)
            && self.job.is_none()
        {
            self.select_when_ready = false;
            return self.hits.get(self.cursor).cloned();
        }
        if self.hits.is_empty() {
            if self.job.is_none() && !self.query.trim().is_empty() {
                ui.label("No matches");
            }
            return None;
        }
        ui.label(format!("{} results", self.hits.len()));
        let moved = matches!(navigated, Some(CursorAction::Changed));
        let busy = self.job.is_some();
        let selected = ui
            .add_enabled_ui(!busy, |ui| self.results(ui, started || moved))
            .inner;
        if selected.is_some() {
            field.request_focus();
        }
        (!busy).then_some(selected).flatten()
    }

    fn query_controls(&mut self, ui: &mut egui::Ui, field_id: egui::Id) -> egui::Response {
        ui.horizontal(|ui| {
            ui.strong("Find");
            ui.menu_button("Sources", |ui| {
                ui.hyperlink_to(
                    "Natural Earth",
                    "https://www.naturalearthdata.com/downloads/10m-cultural-vectors/",
                );
                ui.hyperlink_to("HYG v4.1", sky::catalog::HYG_CREDIT);
                ui.hyperlink_to("Stellarium Modern", sky::catalog::STELLARIUM_CREDIT);
                ui.hyperlink_to(
                    "JPL Solar System Dynamics",
                    "https://ssd.jpl.nasa.gov/orbits.html",
                );
            });
            clip_ui::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("geography-finder-busy"),
                self.job.is_some(),
                "Searching…",
            );
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .for_ui(ui, "Close")
                        .small(),
                )
                .on_hover_text("Escape")
                .clicked()
            {
                self.close();
            }
        });
        let field = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .id(field_id)
                .hint_text("Search places, stars and small bodies")
                .desired_width(ui.available_width())
                .char_limit(128),
        );
        if std::mem::take(&mut self.request_focus) {
            field.request_focus();
        }
        field
    }

    fn close(&mut self) {
        self.open = false;
        self.select_when_ready = false;
        if self.job.take().is_some() {
            self.requested = None;
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        ctx.request_repaint_after(Duration::from_millis(24));
        if let Some(result) = job.poll() {
            self.job = None;
            match result {
                Ok(hits) => {
                    self.hits = hits;
                    self.cursor = 0;
                }
                Err(JobError::QueueFull) => self.requested = None,
                Err(_) => self.hits.clear(),
            }
        }
    }

    fn update_query(&mut self, doc: &Document, catalogs: Catalogs) -> bool {
        static WORKER: LazyLock<BackgroundJobs> =
            LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::Io, 1, 2));
        let query = self.query.trim().to_lowercase();
        let pointer = catalogs.key(&query);
        if self
            .requested
            .as_ref()
            .is_some_and(|key| key.0 == query && key.1 == pointer)
        {
            return false;
        }
        self.requested = Some((query.clone(), pointer));
        self.job = None;
        self.cursor = 0;
        self.select_when_ready = false;
        if query.is_empty() {
            self.hits.clear();
        } else {
            let features = self
                .features
                .get_or_insert_with(|| {
                    doc.features
                        .iter()
                        .map(|f| Arc::<str>::from(f.name.as_str()))
                        .collect()
                })
                .clone();
            self.job = Some(Task::start(
                &WORKER,
                Duration::from_secs(10),
                move |cancel| {
                    search(
                        &query,
                        catalogs.sky.as_deref().and_then(sky::Assets::star_catalog),
                        catalogs.small.as_deref(),
                        catalogs.gaia.as_deref(),
                        &features,
                        cancel,
                    )
                },
            ));
        }
        true
    }

    fn move_cursor(&mut self, ui: &egui::Ui) -> CursorAction {
        use egui::Key;
        let key = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        let last = self.hits.len().saturating_sub(1);
        if key(Key::ArrowDown) {
            self.cursor = self.cursor.saturating_add(1).min(last);
        } else if key(Key::ArrowUp) {
            self.cursor = self.cursor.saturating_sub(1);
        } else if key(Key::Enter) {
            return CursorAction::Select;
        } else {
            return CursorAction::None;
        }
        CursorAction::Changed
    }

    fn results(&mut self, ui: &mut egui::Ui, scroll_to_cursor: bool) -> Option<Hit> {
        let height = 28.0;
        let mut scroll = egui::ScrollArea::vertical().id_salt("geography-find-results");
        if scroll_to_cursor {
            scroll = scroll.vertical_scroll_offset(
                self.cursor.saturating_sub(2) as f32 * (height + ui.spacing().item_spacing.y),
            );
        }
        scroll
            .show_rows(ui, height, self.hits.len(), |ui, indexes| {
                let mut selected = None;
                for index in indexes {
                    let row = &self.hits[index];
                    ui.horizontal(|ui| {
                        row.icon.ui(ui, 15.0, ui.visuals().text_color());
                        let label = format!("{} · {}", row.label, row.context);
                        let item = egui::Button::selectable(index == self.cursor, &label)
                            .wrap_mode(egui::TextWrapMode::Truncate);
                        if ui
                            .add_sized([ui.available_width(), height], item)
                            .on_hover_text(label)
                            .clicked()
                        {
                            self.cursor = index;
                            selected = Some(row.clone());
                        }
                    });
                }
                selected
            })
            .inner
    }
}

enum CursorAction {
    None,
    Select,
    Changed,
}

pub(super) fn constellation_name(code: &str) -> &'static str {
    CONSTELLATIONS
        .iter()
        .find(|(_, alias, _, _)| alias.split_whitespace().next() == Some(code))
        .map_or("—", |(name, _, _, _)| name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_prefers_vegas_catalog_record_and_accepts_its_hr_number() {
        let mut vega = Source {
            source_id: 91262,
            ra: 279.2346,
            dec: 38.7837,
            phot_g_mean_mag: 0.03,
            bp_rp: Some(0.0),
            parallax: Some(130.23),
            parallax_error: Some(0.1),
            pmra: None,
            pmdec: None,
            has_xp_sampled: false,
        }
        .star();
        vega.hip = Some(91262);
        vega.hr = Some(7001);
        vega.name = "Vega".into();
        for query in ["vega", "hip 91262", "hr 7001"] {
            let mut ranked = Vec::new();
            collect_stars(
                query,
                [&vega].into_iter(),
                &AtomicBool::new(false),
                &mut ranked,
            );
            let mut vega_hits = ranked
                .iter()
                .filter(|(_, _, hit)| hit.label.as_ref() == "Vega");
            let (_, _, hit) = vega_hits.next().unwrap();
            assert!(
                matches!(&hit.target, Target::CatalogStar(star) if star.distance_parsecs == vega.distance_parsecs)
            );
            assert!(vega_hits.next().is_none());
        }
    }

    #[test]
    fn fuzzy_find_keeps_exact_matches_across_result_types() {
        let cancel = AtomicBool::new(false);
        let features = [Arc::<str>::from("Mercury")];
        let results = search("mercury", None, None, None, &features, &cancel);
        assert!(
            results
                .iter()
                .any(|hit| matches!(hit.target, Target::Body(199)))
        );
        assert!(
            results
                .iter()
                .any(|hit| matches!(hit.target, Target::Feature(0)))
        );
        let typo = search("mercuyr", None, None, None, &[], &cancel);
        assert!(matches!(typo[0].target, Target::Body(199)));
        let ambiguous = search("cambridge", None, None, None, &[], &cancel);
        assert!(
            ambiguous
                .iter()
                .filter(|hit| hit.label.as_ref() == "Cambridge")
                .count()
                >= 2
        );
    }

    #[test]
    fn candidate_names_and_designations_find_the_bundled_world_offline() {
        let cancel = AtomicBool::new(false);
        for (name, number, alias) in [
            ("orcus", 90482, "2004 dw"),
            ("quaoar", 50000, "2002 lm60"),
            ("gonggong", 225088, "2007 or10"),
            ("sedna", 90377, "2003 vb12"),
        ] {
            for query in [name, &number.to_string(), alias] {
                let hits = search(query, None, None, None, &[], &cancel);
                assert!(
                    matches!(hits[0].target, Target::Body(id) if id == number + 2_000_000),
                    "{query}"
                );
                assert_eq!(hits[0].context.as_ref(), "Dwarf planet candidate");
            }
        }
    }

    #[test]
    fn binary_names_rank_the_system_then_components() {
        for query in [
            "sirius",
            "sirus",
            "alpha centauri",
            "procyon",
            "algol",
            "61 cygni",
            "struve 2398",
        ] {
            let hits = search(query, None, None, None, &[], &AtomicBool::new(false));
            for (hit, member) in hits.iter().take(3).zip([None, Some(0), Some(1)]) {
                let Target::CatalogStar(star) = &hit.target else {
                    panic!("{query}: {}", hit.label)
                };
                assert_eq!(star.binary.unwrap().member, member, "{query}");
            }
            assert!(hits.len() >= 3);
        }
        assert_eq!(
            search("sirius b", None, None, None, &[], &AtomicBool::new(false))[0]
                .label
                .as_ref(),
            "Sirius B"
        );
    }

    #[test]
    fn bundled_search_covers_cities_regions_stars_and_every_constellation() {
        let cancel = AtomicBool::new(false);
        for (query, icon) in [
            ("lincoln nebraska", Icon::Pin),
            ("nebraska", Icon::Layers),
            ("polaris", Icon::Star),
            ("ursa major", Icon::NodeTree),
        ] {
            assert!(
                search(query, None, None, None, &[], &cancel)
                    .iter()
                    .any(|hit| hit.icon == icon),
                "{query}"
            );
        }
        assert_eq!(CONSTELLATIONS.len(), 88);
    }

    #[test]
    fn spacecraft_names_and_aliases_work_without_catalog_downloads() {
        for (query, code) in [
            ("voyager 1", -31),
            ("voyager 2", -32),
            ("pioneer 10", -23),
            ("pioneer 11", -24),
            ("jwst", -170),
            ("hubble", -48),
            ("roman", -211),
            ("parker space probe", -96),
            ("new horizons", -98),
            ("lunar module eagle", 301),
            ("lunar module", 301),
            ("tranquility base", 301),
        ] {
            let hits = search(query, None, None, None, &[], &AtomicBool::new(false));
            assert!(
                matches!(hits.first().map(|h| &h.target),Some(Target::Mission(m)) if m.code==code),
                "{query}"
            );
        }
    }

    #[test]
    fn ctrl_f_keeps_conflicting_results_and_selects_a_result() {
        use egui_kittest::{Harness, kittest::Queryable};
        let doc = Document::geojson(
            br#"{
            "type": "FeatureCollection",
            "features": [{"type":"Feature","properties":{"name":"Mercury"},
                "geometry":{"type":"Point","coordinates":[0,0]}}]
        }"#,
        )
        .unwrap();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(360.0, 480.0))
            .with_context_setup(clip_ui::icons::install_image_loaders)
            .build_ui_state(
                |ui, (finder, doc, selected)| {
                    finder.shortcut(ui.ctx());
                    if finder.open
                        && let Some(hit) = finder.ui(ui, doc, Catalogs::default())
                    {
                        *selected = Some(hit.target);
                    }
                },
                (Finder::default(), doc, None),
            );

        harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
        harness.step();
        assert!(harness.state().0.open);
        harness
            .input_mut()
            .events
            .push(egui::Event::Text("Mercury".into()));
        harness.step();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while harness.state().0.job.is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "Map search did not finish"
            );
            std::thread::sleep(Duration::from_millis(5));
            harness.step();
        }
        harness.get_by_label("Mercury · Open file feature");
        harness.get_by_label("Mercury · Planet");
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert!(matches!(harness.state().2, Some(Target::Body(199))));
    }

    #[test]
    fn updating_query_retains_prior_hits_until_cleared() {
        let doc = Document::geojson(
            br#"{
            "type": "FeatureCollection",
            "features": [{"type":"Feature","properties":{"name":"Harbor Point"},
                "geometry":{"type":"Point","coordinates":[0,0]}}]
        }"#,
        )
        .unwrap();
        let mut finder = Finder {
            open: true,
            query: "Harbor".into(),
            requested: Some(("harbor".into(), [0; 3])),
            hits: vec![Hit {
                label: Arc::from("Harbor Point"),
                context: Arc::from("Feature"),
                icon: Icon::Pin,
                target: Target::Feature(0),
            }],
            ..Default::default()
        };

        finder.query = "Harbor City".into();
        assert!(finder.update_query(&doc, Catalogs::default()));
        assert!(finder.job.is_some());
        assert_eq!(finder.hits.len(), 1);

        finder.query.clear();
        assert!(finder.update_query(&doc, Catalogs::default()));
        assert!(finder.job.is_none());
        assert!(finder.hits.is_empty());
    }
}
