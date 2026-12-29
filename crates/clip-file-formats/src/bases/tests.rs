use super::*;
use std::fs;

const FIXTURE: &str = r#"
filters:
  and:
    - file.hasTag("book")
    - file.ext == "md"
formulas:
  value: price / pages
properties:
  file.name:
    displayName: Title
views:
  - name: Reading
    type: table
    order: [file.name, note.status, rating, formula.value]
    filters:
      not:
        - 'status == "finished"'
    sort:
      - property: rating
        direction: DESC
    summaries:
      rating: Average
  - name: Shelf
    type: cards
    order: [file.name, author]
    groupBy:
      property: author
      direction: ASC
    limit: 1
"#;

#[test]
fn manual_order_replaces_only_the_saved_sort_caption() {
    let base = Base::parse(FIXTURE).unwrap();
    let view = &base.views[0];
    let saved = base.criteria(view);
    let active = base.criteria_with_sort(view, Some(("rating", false)));
    assert!(saved.contains("Sort by rating DESC"));
    assert_eq!(active, saved.replace("rating DESC", "rating ASC"));
    assert_eq!(base.criteria(view), saved);
}

#[test]
fn local_metadata_filters_sorts_groups_aggregates_and_uses_numeric_formulas() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Reading.base");
    fs::write(&path, FIXTURE).unwrap();
    for (title, rating, status) in [
        ("One", 3, "reading"),
        ("Two", 5, "paused"),
        ("Three", 4, "finished"),
    ] {
        fs::write(root.path().join(format!("{title}.md")),format!("---\ntags: [book]\nprice: 20\npages: 100\nrating: {rating}\nstatus: {status}\nauthor: Ada\n---\n")).unwrap();
    }
    fs::write(root.path().join("Other.md"), "---\ntags: [film]\n---\n").unwrap();
    let result = Snapshot::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
    let table = result.sheets[0].as_ref().unwrap();
    assert_eq!(table.columns[0], "Title");
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[0].values, ["Two", "paused", "5", "0.2"]);
    assert_eq!(table.rows[1].path, "One.md");
    assert_eq!(table.summary[2], "Average · 4.00");
    let cards = result.sheets[1].as_ref().unwrap();
    assert_eq!(cards.rows.len(), 1);
    assert_eq!(cards.rows[0].group.as_deref(), Some("Ada"));
}

#[test]
fn folder_filters_and_inline_tags_are_bounded_and_skip_links_and_hidden_files() {
    let root = tempfile::tempdir().unwrap();
    let notes = root.path().join("Books");
    fs::create_dir(&notes).unwrap();
    let path = notes.join("Atlas.md");
    fs::write(&path, "# Atlas\n#book/history [[History#Overview|Read]]").unwrap();
    fs::write(notes.join(".private.md"), "#book").unwrap();
    std::os::unix::fs::symlink(&path, notes.join("alias.md")).unwrap();
    let yaml = r#"
filters:
  and:
    - file.inFolder("Books")
    - file.hasTag("book")
    - file.hasLink("History")
views: [{type: list, name: Books}]
"#;
    let result = Snapshot::from_source(
        yaml.into(),
        &root.path().join("Base.md"),
        &AtomicBool::new(false),
        CompanionScope::Local,
    )
    .unwrap();
    let sheet = result.sheets[0].as_ref().unwrap();
    assert_eq!(sheet.rows.len(), 1);
    assert_eq!(sheet.rows[0].path, "Books/Atlas.md");
}

#[test]
fn source_only_and_unknown_predicates_never_expose_unfiltered_rows() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Notes.base");
    fs::write(root.path().join("Hidden.md"), "text").unwrap();
    fs::write(&path, "views: [{type: table, name: Notes}]").unwrap();
    let result =
        Snapshot::load(&path, &AtomicBool::new(false), CompanionScope::SourceOnly).unwrap();
    assert!(result.sheets[0].as_ref().unwrap().rows.is_empty());
    assert!(result.coverage.contains("Source only"));
    fs::write(
        &path,
        "filters: plugin.where(true)\nviews: [{type: table, name: Notes}]",
    )
    .unwrap();
    let result = Snapshot::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
    assert!(result.sheets[0].is_err());
    assert!(Snapshot::load(&path, &AtomicBool::new(true), CompanionScope::Local).is_err());
    assert!(Base::parse("views: []").is_err());
    assert!(Base::parse(&".".repeat(MAX_BYTES + 1)).is_err());
}
fn query(files: &[(&str, &str)], yaml: &str) -> Result<Sheet, String> {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        fs::write(dir.path().join(name), text).unwrap();
    }
    let path = dir.path().join("Demo.base");
    fs::write(&path, yaml).unwrap();
    let mut snapshot = Snapshot::load(&path, &AtomicBool::new(false), CompanionScope::Local)?;
    snapshot.sheets.remove(0)
}

#[test]
fn formulas_resolve_dependencies_and_group_before_custom_summaries() {
    let sheet = query(
        &[
            ("A.md", "---\ncost-usd: 4\ncategory: New\n---"),
            ("B.md", "---\ncost-usd: 7\n---"),
            ("C.md", "---\ncost-usd: 12\ncategory: Closed\n---"),
            ("D.md", "---\ncost-usd: 0\ncategory: New\n---"),
        ],
        r#"
filters:
  and:
    - file.ext == "md"
    - 'formula.net > 0 && (true || invalid())'
formulas:
  amount: 'if(!category.isEmpty(), "$" + formula.net.toFixed(2), "Pending")'
  net: '(note["cost-usd"] - 1) * 2 + 6 / 3'
summaries:
  Total: 'values.reduce(acc + value, 0)'
  Estimate: 'values.filter(value.isType("number")).map(value * 2).mean().round(1)'
views:
  - name: Cost
    type: table
    order: [file.name, formula.amount, formula.net, cost-usd]
    groupBy: {property: category}
    groupOrder: [null, New]
    summaries:
      formula.net: Total
      cost-usd: Estimate
"#,
    )
    .unwrap();
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    assert_eq!(sheet.rows.len(), 2);
    assert_eq!(sheet.rows[0].values, ["B", "Pending", "14", "7"]);
    assert_eq!(sheet.rows[1].values, ["A", "$8.00", "8", "4"]);
    assert_eq!(sheet.summary, ["", "", "Total · 22", "Estimate · 11"]);
}

#[test]
fn link_queries_follow_snapshot_files_and_never_read_the_attachment() {
    let sheet = query(&[
        ("Start.md", "---\nsubject: '[[Atlas|See also]]'\n---\n[[Atlas]] ![[cover.png]] #book/map"),
        ("Atlas.md", "---\narea: North\n---\n[[Demo.base]]"),
        ("cover.png", "not an image"),
    ], r#"
filters: 'file.hasTag("film", "book") && file.hasLink(link("Atlas")) && subject.linksTo(this.file)'
formulas:
  area: 'subject.asFile().properties["area"]'
  links: 'file("Atlas").backlinks.contains(file.asLink())'
  cover: 'file.embeds[0].asFile().size'
  self: 'this.file.name'
  missing: 'file("../secret").isEmpty()'
  lookup: 'file.properties.keys().contains("subject")'
views:
  - name: Links
    type: list
    order: [file.name, formula.area, formula.links, formula.cover, formula.self, formula.missing, formula.lookup]
"#).unwrap();
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    assert_eq!(sheet.rows.len(), 1);
    assert_eq!(
        sheet.rows[0].values,
        ["Start", "North", "true", "12", "Demo.base", "true", "true"]
    );
}

#[test]
fn date_regex_and_collection_methods_compose_in_a_single_query() {
    let sheet = query(
        &[(
            "Read.md",
            "---\nauthor: Ada Jones\npublished: 2024-01-31\n---",
        )],
        r#"
filters: 'file.hasProperty("author") && /^ada /i.matches(author) && published.isType("date")'
formulas:
  next: '(published + "1M").format("YYYY-MM-DD")'
  days: '(date("2024-01-07") - date("2024-01-01")) / duration("1d")'
  by: 'author.replace(/(\w+) (\w+)/g, "$2, $1")'
  names: 'author.lower().split(" ").map(index + "-" + value.title()).reverse().join("; ")'
  result: '[3, [5, 2, 3]].flat().unique().sort().slice(-2).reduce(acc + value, 0)'
  checked: 'if([1,2].containsAll(1, 2), {label: "yes"}.label, invalid())'
views:
  - name: Collection
    type: cards
    order: [formula.next, formula.days, formula.by, formula.names, formula.result, formula.checked]
"#,
    )
    .unwrap();
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    assert_eq!(
        sheet.rows[0].values,
        [
            "2024-02-29",
            "6",
            "Jones, Ada",
            "1-Jones; 0-Ada",
            "8",
            "yes"
        ]
    );
}

#[test]
fn invalid_filters_fail_closed_and_invalid_cells_are_reported() {
    let base = r#"
formulas:
  cyclic: formula.recursive
  recursive: formula.cyclic
  heavy: '"abc".repeat(65536)'
views:
  - name: Broken
    type: table
    order: [file.name, formula.cyclic, formula.heavy]
"#;
    let sheet = query(&[], base).unwrap();
    assert_eq!(sheet.rows[0].values, ["Demo.base", "", ""]);
    assert_eq!(sheet.warnings.len(), 2);
    for predicate in [
        "formula.cyclic",
        "formula.heavy",
        "unknown.plugin()",
        "false || bad()",
    ] {
        assert!(query(&[], &format!("filters: '{predicate}'\n{base}")).is_err());
    }
}
#[test]
fn local_paths_prefer_siblings_and_disallow_traversal_above_the_root() {
    let root = tempfile::tempdir().unwrap();
    let sub = root.path().join("Reading");
    fs::create_dir(&sub).unwrap();
    fs::write(root.path().join("Atlas.md"), "").unwrap();
    fs::write(sub.join("Atlas.md"), "").unwrap();
    fs::write(sub.join("Index.md"), "[Top](../Atlas.md)").unwrap();
    let yaml = r#"
filters: file.basename == "Index"
formulas:
  sibling: 'file("Atlas").path'
  parent: 'file("../Atlas").path'
  escape: 'file("../../Atlas").isEmpty()'
  target: file.links[0].asFile().path
views:
  - name: Links
    type: table
    order: [formula.sibling, formula.parent, formula.escape, formula.target]
"#;
    let snapshot = Snapshot::from_source(
        yaml.into(),
        &root.path().join("Demo.base"),
        &AtomicBool::new(false),
        CompanionScope::Local,
    )
    .unwrap();
    assert_eq!(
        snapshot.sheets[0].as_ref().unwrap().rows[0].values,
        ["Reading/Atlas.md", "Atlas.md", "true", "Atlas.md"]
    );
}

#[test]
fn many_small_predicates_cannot_bypass_the_regex_limit() {
    let yaml = format!(
        "filters:\n  and:\n{}views: [{{name: Test, type: table}}]",
        "    - '/x/.matches(file.name)'\n".repeat(65)
    );
    assert!(
        query(&[], &yaml)
            .unwrap_err()
            .contains("Too many regular expressions")
    );
}
#[test]
fn built_in_summaries_keep_numbers_dates_and_booleans_typed() {
    let sheet = query(&[
        ("A.md", "---\nscore: 1\nread: true\nstarted: 2025-01-01\n---"),
        ("B.md", "---\nscore: 5\nread: false\nstarted: 2025-03-01\n---"),
        ("C.md", "---\nread: true\n---"),
    ], r#"
filters: file.ext == "md"
formulas:
  spread: score
  typical: score
  missing: score
  first: started
  last: started
views:
  - name: Totals
    type: table
    order: [score, formula.spread, formula.typical, formula.missing, formula.first, formula.last, read]
    summaries:
      score: Range
      formula.spread: Stddev
      formula.typical: Median
      formula.missing: Empty
      formula.first: Earliest
      formula.last: Latest
      read: Checked
"#).unwrap();
    assert_eq!(
        sheet.summary,
        [
            "Range · 4",
            "Stddev · 2",
            "Median · 3",
            "Empty · 1",
            "Earliest · 2025-01-01",
            "Latest · 2025-03-01",
            "Checked · 2",
        ]
    );
}

#[test]
fn a_partial_inventory_still_resolves_this_and_never_loads_urls() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..200 {
        fs::write(dir.path().join(format!("{i}.txt")), "").unwrap();
    }
    let path = dir.path().join("Demo.base");
    let yaml = r#"
filters: file == this.file
formulas:
  safe: 'file(link("https://example.invalid")).isEmpty()'
  url: 'link("https://example.invalid").endsWith(".invalid")'
  image: 'image("https://example.invalid/preview.jpg")'
  markup: 'html(escapeHTML("<b>"))'
views:
  - name: Origin
    type: table
    order: [file.name, formula.safe, formula.url, formula.image, formula.markup]
"#;
    fs::write(&path, yaml).unwrap();
    let snapshot = Snapshot::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
    assert!(snapshot.coverage.contains("partial scan"));
    let sheet = snapshot.sheets[0].as_ref().unwrap();
    assert_eq!(sheet.rows.len(), 1);
    assert_eq!(
        sheet.rows[0].values,
        [
            "Demo.base",
            "true",
            "true",
            "https://example.invalid/preview.jpg",
            "&lt;b&gt;"
        ]
    );
}
