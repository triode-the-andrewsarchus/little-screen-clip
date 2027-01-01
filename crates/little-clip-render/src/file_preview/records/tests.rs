use super::*;
use std::fs;

use super::super::tests::summary;

#[test]
fn calendar_lists_event_times_and_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agenda.ICS");
    fs::write(
        &path,
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Weekend\r\nBEGIN:VEVENT\r\nUID:example\r\nDTSTART:20270103T130000Z\r\nSUMMARY:Walk\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    let card = summary(&path);
    assert_eq!(card.title, "Weekend");
    assert_eq!(card.rows[0].1, "Walk");
    assert!(card.rows[0].0.contains("13:00"));
}

#[test]
fn email_shows_an_inert_message_excerpt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("message.eml");
    fs::write(
        &path,
        concat!(
            "From: Studio <studio@example.test>\r\n",
            "Subject: Delivery\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<p>Delivery tomorrow.</p><img src=\"file:///dev/random\">",
            "<script>doNotExecute()</script>"
        ),
    )
    .unwrap();
    let card = summary(&path);
    assert_eq!(card.title, "Delivery");
    assert!(
        card.rows
            .iter()
            .any(|(key, value)| { key == "Message" && value == "Delivery tomorrow." })
    );
}

#[test]
fn board_and_base_keep_external_resources_inert() {
    let dir = tempfile::tempdir().unwrap();
    let board = dir.path().join("board.canvas");
    fs::write(
        &board,
        br#"{"nodes":[
             {"id":"a","x":0,"y":0,"width":100,"height":100,"type":"text","text":"Review"},
             {"id":"b","x":100,"y":0,"width":100,"height":100,"type":"file","file":"missing.canvas"},
             {"id":"c","x":200,"y":0,"width":100,"height":100,"type":"link","url":"https://invalid.example"}
           ],"edges":[{"id":"ab","fromNode":"a","toNode":"b"}]}"#,
    ).unwrap();
    let card = summary(&board);
    assert!(card.subtitle.contains("Nodes 3 · Connections 1"));
    assert_eq!(card.rows[0], ("Text".into(), "Review".into()));
    assert_eq!(card.rows[1], ("File".into(), "missing.canvas".into()));
    let base = dir.path().join("board.base");
    fs::write(
        &base,
        "filters: 'file.hasTag(\"project\")'\nviews:\n  - type: table\n    name: Projects\n    order: [file.name, status]\n",
    )
    .unwrap();
    let card = summary(&base);
    assert_eq!(card.rows[0], ("Projects".into(), "table".into()));
    assert_eq!(
        card.rows[2],
        ("Criteria".into(), "file.hasTag(\"project\")".into())
    );
    assert!(load(&base, &true.into()).is_none());
}

#[test]
fn toolpath_reports_program_coordinates() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["path.gco", "path.GCODE"] {
        let path = dir.path().join(name);
        fs::write(&path, "G21\nG90\nG1 X3 Y4 F300\nG1 X6 Y8\nM2\n").unwrap();
        let card = summary(&path);
        assert!(card.subtitle.contains("Moves 2 · 10.0 mm"));
        assert_eq!(card.rows[0], ("X".into(), "0.00–6.00 mm".into()));
    }
}

#[test]
fn sqlite_lists_declared_schema_from_main_file_only() {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../clip-file-manager/tests/fixtures/database/harbor.sqlite");
    for name in ["harbor.db", "harbor.db3", "harbor.sqlite", "harbor.sqlite3"] {
        let path = dir.path().join(name);
        let wal = dir.path().join(format!("{name}-wal"));
        fs::copy(&source, &path).unwrap();
        fs::write(&wal, b"unrelated bytes").unwrap();
        let card = summary(&path);
        assert_eq!(card.rows[0], ("Table".into(), "ports".into()));
        assert!(card.rows.contains(&("View".into(), "summary".into())));
        assert_eq!(fs::read(&wal).unwrap(), b"unrelated bytes");
        assert!(!dir.path().join(format!("{name}-shm")).exists());
    }
    let invalid = dir.path().join("wrong.db");
    fs::write(&invalid, "This is a text file").unwrap();
    assert!(load(&invalid, &false.into()).is_none());
}

#[test]
fn notebook_lists_saved_cells_without_displaying_output_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("survey.ipynb");
    let document = serde_json::json!({
        "nbformat": 4, "metadata": {"kernelspec": {"display_name": "Python 3"}},
        "cells": [
            {"cell_type": "markdown", "source": ["\n", "# Tide readings"]},
            {"cell_type": "code", "source": "readings()", "execution_count": 4,
             "outputs": [{"output_type":"error","ename":"ValueError","evalue":"private traceback"}]}
        ]
    });
    fs::write(&path, document.to_string()).unwrap();
    let card = summary(&path);
    assert_eq!(card.subtitle, "2 cells · Python 3");
    assert_eq!(card.rows[0], ("Markdown".into(), "# Tide readings".into()));
    assert_eq!(
        card.rows[1],
        ("Code [4] · Error".into(), "readings()".into())
    );
    assert!(load(&path, &true.into()).is_none());
    fs::write(&path, "{}").unwrap();
    assert!(load(&path, &false.into()).is_none());
}

#[test]
fn outlook_clips_show_the_subject_and_saved_attachment_name() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures");
    for name in ["harbor.msg", "harbor.oft", "winmail.dat"] {
        let card = summary(&root.join(name));
        assert!(card.title.starts_with("Harbor"), "{name}");
        assert!(
            card.rows
                .iter()
                .any(|(label, value)| label == "Attachment" && value == "plan.txt")
        );
    }
    assert!(!candidate(&root.join("other.dat")));
}
