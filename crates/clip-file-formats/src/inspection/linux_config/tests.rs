use super::super::Visual;
use super::*;

static RUN: AtomicBool = AtomicBool::new(false);

fn graph(report: &Report) -> &super::super::graph::Graph {
    let Visual::Graph(graph) = &report.visual else {
        panic!("Missing configuration graph")
    };
    assert_eq!(graph.nodes.len(), report.rows.len());
    graph
}

#[test]
fn unit_links_keep_ordering_separate_from_dependencies_and_retain_resets() {
    let source = concat!(
        "# Header\n[Unit]\nDescription=Example\n",
        "Wants=bus.socket store.mount\nAfter=bus.socket\n",
        "[Service]\nExecStart=\nExecStart=/bin/example \\\n",
        "; continuation comment\n --opt=a=b $HOME\nEnvironmentFile=-%t/app.env\n",
        "[Install]\nWantedBy=multi-user.target\n",
    );
    let report = parse(source, "service", &RUN).unwrap();
    let g = graph(&report);
    assert!(g.sheets.iter().any(|v| v == "Declared links"));
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "bus.socket" && r.value == "Ordering")
    );
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "store.mount" && r.value == "Dependency")
    );
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "multi-user.target" && r.value == "Installation")
    );
    let commands = report
        .rows
        .iter()
        .zip(&g.nodes)
        .filter(|(r, n)| g.sheets[n.sheet] == "Service" && r.name == "ExecStart")
        .map(|(r, _)| r.value.as_str())
        .collect::<Vec<_>>();
    assert_eq!(commands, ["", "/bin/example   --opt=a=b $HOME"]);
    assert!(report.rows.iter().any(|r| r.value == "-%t/app.env"));
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.detail.contains("continuation comment"))
    );
}

#[test]
fn desktop_locales_actions_and_literal_fields_are_searchable() {
    let raw = "\u{feff}[Desktop Entry]\r\nType=Application\r\nName[fr]=Étude\r\nName=Study\r\nExec=app %U\r\nIcon=/no/such/icon\r\nMimeType=image/jpeg;image/png;\r\nActions=Open;\r\n[Desktop Action Open]\r\nExec=app --open %f";
    let report = parse(raw, "desktop", &RUN).unwrap();
    assert!(report.summary.starts_with("Study"));
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "Name[fr]" && r.value == "Étude")
    );
    assert!(report.rows.iter().any(|r| {
        r.detail
            .contains("[Desktop Action Open]\nExec=app --open %f")
    }));
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.value == "image/jpeg;image/png;")
    );
    assert!(!report.limited);
}

#[test]
fn unit_suffixes_accept_applicable_sections_and_dbus_is_distinct() {
    for (ext, section, key) in [
        ("service", "Unit", "SuccessAction=reboot-force"),
        ("timer", "Timer", "OnCalendar=Mon *-*-* 07:00:00"),
        ("socket", "Socket", "ListenStream=%t/app.sock"),
        ("path", "Path", "DirectoryNotEmpty=/tmp/inbox"),
        ("mount", "Mount", "Where=/var/data"),
        ("target", "Unit", "Requires=network.target"),
    ] {
        let raw = format!("[{section}]\n{key}\n");
        assert!(recognizes(ext, raw.as_bytes()));
        let doc = parse(&raw, ext, &RUN).unwrap();
        assert_eq!(doc.title, format!("systemd {ext}"));
        assert!(doc.rows.iter().any(|r| r.detail.contains(key)));
    }
    let bus = parse(
        "[D-BUS Service]\nName=org.example.App\nExec=/bin/app",
        "service",
        &RUN,
    )
    .unwrap();
    assert_eq!(bus.title, "D-Bus service");
}

#[test]
fn rules_keep_quoted_commas_matches_effects_and_partial_lines() {
    let raw = concat!(
        "# Camera\nSUBSYSTEM==\"usb\", ATTRS{idVendor}==i\"ABCD\",\\\n",
        " ATTR{idProduct}!=\"00,12\",, MODE:=\"0660\", SYMLINK+=\"my-camera\", RUN+=\"echo \\\"x,y\\\"\"\n",
        "ENV{KEY}==\"unterminated\n",
        "LABEL=\"done\"\n",
    );
    let report = parse(raw, "rules", &RUN).unwrap();
    assert_eq!(report.summary, "Rules 2 · Matches 3 · Assignments 4");
    assert!(report.limited);
    let first = &report.rows[0];
    assert!(first.detail.contains("ATTRS{idVendor}==i\"ABCD\""));
    assert!(first.detail.contains("ATTR{idProduct}!=\"00,12\""));
    assert!(first.detail.contains("RUN+=\"echo \\\"x,y\\\"\""));
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.detail.contains("unterminated"))
    );
    assert_eq!(graph(&report).edges.first(), Some(&(0, 1)));
}

#[test]
fn unrelated_extensions_binary_payloads_and_oversized_lines_stay_out() {
    for (ext, raw) in [
        ("rules", "alert tcp any any -> any 80 (msg:\"alert\";)"),
        ("rules", "-A INPUT -j DROP"),
        ("rules", "UNRELATED=\"file\""),
        ("service", "[Database]\nport=123"),
        ("desktop", "[Unit]\nDescription=Test"),
        ("path", "M0,0 L1,1"),
        ("path", "[Path]\nDirectoryNotEmpty=/bad\0"),
        ("ini", "[Service]\nExecStart=/bin/app"),
    ] {
        assert!(!recognizes(ext, raw.as_bytes()));
    }
    let raw = format!("[Desktop Entry]\nName={}", "x".repeat(LINE_LIMIT));
    assert!(parse(&raw, "desktop", &RUN).is_err());
    assert!(parse("[Timer]\nOnBootSec=1m", "timer", &AtomicBool::new(true)).is_err());
}

#[test]
fn compare_preserves_repeated_settings_once_per_section_and_rule() {
    let source = concat!(
        "# Notes\n[Unit]\nAfter=db.service\n",
        "[Service]\nExecStart=\n",
        "[Service]\nExecStart=app --user=x",
    );
    let mut doc = parse(source, "service", &RUN).unwrap();
    assert_eq!(
        graph(&doc)
            .sheets
            .iter()
            .filter(|s| *s == "Service")
            .count(),
        2
    );
    comparison_rows(&mut doc);
    let values = doc
        .rows
        .iter()
        .map(|row| (row.name.as_str(), row.value.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            ("[Unit] After", "db.service"),
            ("[Service] ExecStart", ""),
            ("[Service] ExecStart", "app --user=x")
        ]
    );
    let line = "SUBSYSTEM==\"usb\", TAG+=\"uaccess\"";
    let mut rules = parse(line, "rules", &RUN).unwrap();
    comparison_rows(&mut rules);
    assert_eq!(rules.rows.len(), 1);
    assert_eq!(rules.rows[0].value, line);
}
