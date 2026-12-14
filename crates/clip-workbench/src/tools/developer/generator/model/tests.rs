use super::*;

fn run(schema: &Schema) -> Output {
    generate(schema.clone(), &AtomicBool::new(false)).unwrap()
}
fn table(kinds: Vec<Kind>) -> Schema {
    let fields = kinds
        .into_iter()
        .enumerate()
        .map(|(i, k)| Field::new(i as u64, k.default_name(), k))
        .collect();
    Schema {
        fields,
        ..Schema::default()
    }
}
fn invalid(schema: &Schema) -> bool {
    generate(schema.clone(), &AtomicBool::new(false)).is_err()
}

#[test]
fn catalog_produces_matching_profiles_and_consistent_columns() {
    let mut schema = table(Kind::catalog());
    let base = run(&schema);
    assert_eq!(base.text, run(&schema).text);
    for row in &base.rows {
        let value = |name: &str| &row[base.names.iter().position(|s| s == name).unwrap()];
        assert_eq!(
            value("name"),
            format!("{} {}", value("first_name"), value("last_name"))
        );
        assert_eq!(value("email"), format!("{}@example.org", value("username")));
        assert_eq!(
            value("address"),
            format!(
                "{}, {}, {} {}, {}",
                value("street"),
                value("city"),
                value("state"),
                value("postal_code"),
                value("country")
            )
        );
        assert_eq!(
            uuid::Uuid::parse_str(value("uuid"))
                .unwrap()
                .get_version_num(),
            4
        );
        assert!(
            value("ipv4")
                .parse::<std::net::Ipv4Addr>()
                .unwrap()
                .is_documentation()
        );
        assert!(value("ipv6").starts_with("2001:db8:"));
        assert_eq!(u8::from_str_radix(&value("mac")[..2], 16).unwrap() & 3, 2);
        assert!(value("url").ends_with(value("username")));
    }
    for f in Format::ALL {
        schema.format = f;
        assert_eq!(base.rows, run(&schema).rows);
    }
}

#[test]
fn streams_survive_schema_edits_and_null_toggles() {
    let mut s = table(vec![
        Kind::Integer {
            min: i64::MIN,
            max: i64::MAX,
        },
        Kind::Uuid,
        Kind::FullName,
    ]);
    s.rows = 60;
    let before = run(&s);
    s.fields[0].name = "renamed".into();
    s.fields[1].kind = Kind::RandomString { length: 127 };
    s.fields
        .insert(1, Field::new(488, "extra", Kind::Boolean { true_pct: 90 }));
    s.fields.reverse();
    s.rows = 68;
    let after = run(&s);
    for (a, b) in before.rows.iter().zip(&after.rows) {
        assert_eq!(a[0], b[3]);
        assert_eq!(a[2], b[0]);
    }
    s.fields[3].null_pct = 40;
    let nullable = run(&s);
    assert!(nullable.rows.iter().any(|r| &r[3] == "NULL"));
    for (a, b) in after.rows.iter().zip(nullable.rows) {
        if &b[3] != "NULL" {
            assert_eq!(a[3], b[3]);
        }
    }
    s.seed += 1;
    assert_ne!(after.rows[0][1], run(&s).rows[0][1]);
}

#[test]
fn exported_text_roundtrips_delimiters_quotes_and_nulls() {
    let text = "\t'quoted' \"é\", newline\r\n\\x";
    let mut s = table(vec![
        Kind::Constant(text.into()),
        Kind::Integer { min: -3, max: -3 },
        Kind::Boolean { true_pct: 100 },
        Kind::FullName,
    ]);
    s.fields[0].name = "a\"b".into();
    s.fields[3].null_pct = 100;
    s.table = "a table\"s".into();
    for (format, delimiter) in [(Format::Csv, b','), (Format::Tsv, b'\t')] {
        s.format = format;
        let output = run(&s);
        let mut csv = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .from_reader(output.text.as_bytes());
        assert_eq!(csv.headers().unwrap().get(0), Some("a\"b"));
        let mut count = 0;
        for row in csv.records() {
            assert_eq!(
                row.unwrap().iter().collect::<Vec<_>>(),
                [text, "-3", "true", ""]
            );
            count += 1;
        }
        assert_eq!(count, s.rows);
        assert_eq!(&output.rows[0][3], "NULL");
    }
    s.format = Format::Json;
    let j: serde_json::Value = serde_json::from_str(&run(&s).text).unwrap();
    assert_eq!(j[0]["a\"b"], text);
    assert_eq!(j[0]["number"], -3);
    assert_eq!(j[0]["active"], true);
    assert!(j[0]["name"].is_null());
    s.format = Format::Sql;
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(
        r#"CREATE TABLE "a table""s" ("a""b" TEXT,number INTEGER,active INTEGER,name TEXT)"#,
    )
    .unwrap();
    db.execute_batch(&run(&s).text).unwrap();
    let result = db
        .query_row(r#"SELECT * FROM "a table""s" LIMIT 1"#, [], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })
        .unwrap();
    assert_eq!(result, (text.into(), -3, true, None));
}

#[test]
fn fixed_precision_patterns_and_sequences() {
    let s = table(vec![
        Kind::PrimaryKey {
            first: 21,
            step: -2,
        },
        Kind::Decimal {
            min: -0.29,
            max: -0.29,
            precision: 2,
        },
        Kind::Pattern(r"\#\A\a\*\\-Aa#*".into()),
        Kind::Choice("x\ny".into()),
    ]);
    let out = run(&s);
    for (i, r) in out.rows.iter().enumerate() {
        assert_eq!(&r[0], (21 - 2 * i as i64).to_string());
        assert_eq!(&r[1], "-0.29");
        let token = r[2].strip_prefix("#Aa*\\-").unwrap().as_bytes();
        assert!(
            token[0].is_ascii_uppercase()
                && token[1].is_ascii_lowercase()
                && token[2].is_ascii_digit()
                && token[3].is_ascii_alphanumeric()
        );
        assert!(matches!(&r[3], "x" | "y"));
    }
}

#[test]
fn timestamp_units_before_epoch_and_leap_day() {
    for (format, expected) in TimeFormat::ALL.into_iter().zip([
        "1969-12-31T23:59:59Z",
        "1969-12-31 23:59:59",
        "1969-12-31",
        "23:59:59",
        "-1",
        "-1000",
        "-1000000",
        "-1000000000",
    ]) {
        let time = "1969-12-31 23:59:59";
        let s = table(vec![Kind::Timestamp {
            start: time.into(),
            end: time.into(),
            format,
        }]);
        assert_eq!(&run(&s).rows[0][0], expected);
    }
    let s = table(vec![Kind::Timestamp {
        start: "2024-02-29".into(),
        end: "2024-02-29".into(),
        format: TimeFormat::Iso,
    }]);
    assert!(run(&s).rows.iter().all(|r| r[0].starts_with("2024-02-29T")));
}
#[test]
fn blocks_invalid_schema_and_bounded_output() {
    let mut s = Schema::default();
    s.fields[0].null_pct = 1;
    assert!(invalid(&s));
    s.fields[0].null_pct = 0;
    let id = s.fields[1].id;
    s.fields[1].id = 1;
    assert!(invalid(&s));
    s.fields[1].id = id;
    s.fields[1].name = "ID".into();
    assert!(invalid(&s));
    for kind in [
        Kind::PrimaryKey {
            first: i64::MAX,
            step: 1,
        },
        Kind::PrimaryKey { first: 1, step: 0 },
        Kind::Integer { min: 2, max: 1 },
        Kind::Boolean { true_pct: 101 },
        Kind::Decimal {
            min: f64::NAN,
            max: 0.,
            precision: 0,
        },
        Kind::Decimal {
            min: 0.001,
            max: 0.009,
            precision: 2,
        },
        Kind::Choice(" , ".into()),
        Kind::Pattern("abc\\".into()),
        Kind::RandomString { length: 1025 },
        Kind::Email {
            domain: "@example".into(),
        },
        Kind::Timestamp {
            start: "1000-01-01".into(),
            end: "2025-03-15".into(),
            format: TimeFormat::Nanos,
        },
    ] {
        assert!(invalid(&table(vec![kind])));
    }
    let mut s = table(vec![]);
    assert!(invalid(&s));
    s.fields = (0..65)
        .map(|i| Field::new(i, i.to_string(), Kind::Uuid))
        .collect();
    assert!(invalid(&s));
    s.fields.pop();
    s.rows = 5001;
    assert!(invalid(&s));
    s.rows = 0;
    assert!(invalid(&s));
    s = table(vec![Kind::Constant("x".repeat(4096))]);
    s.rows = 5000;
    assert_eq!(
        generate(s.clone(), &AtomicBool::new(true)).unwrap_err(),
        "Cancelled"
    );
    assert!(
        generate(s, &AtomicBool::new(false))
            .unwrap_err()
            .contains("16 MiB")
    );
}
