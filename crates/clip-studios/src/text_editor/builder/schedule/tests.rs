use super::super::tests::render;
use super::*;

const BUILD: &str = include_str!("../../../../../../docs/examples/diagrams/build.mermaid");
fn checked(s: &str) -> Schedule {
    let schedule = Schedule::read(s).unwrap_or_else(|e| panic!("{e}\n{s}"));
    render(Format::Mermaid, s);
    schedule
}

#[test]
fn shifting_a_task_propagates_dependencies_without_rewriting_them() {
    let s = BUILD.replace('\n', "\r\n");
    let chart = checked(&s);
    let moved = chart.jobs[0]
        .retime(&s, &chart.calendar, Edge::Move, 2 * DAY)
        .unwrap();
    assert_eq!(moved, s.replace("08-01", "08-03"));
    let after = checked(&moved);
    assert_eq!(
        after.jobs[1].times.start,
        shift(chart.jobs[1].times.start, 2 * DAY).unwrap()
    );
    assert_eq!(
        after.jobs[3].times.start,
        shift(chart.jobs[3].times.start, 2 * DAY).unwrap()
    );
    assert_eq!(after.jobs[2].times.start, chart.jobs[2].times.start);
    assert!(!chart.jobs[1].movable(&chart.calendar));
    let longer = chart.jobs[1]
        .retime(&s, &chart.calendar, Edge::Finish, 3 * DAY)
        .unwrap();
    assert_eq!(longer, s.replace("pins, 5d", "pins, 8d"));
    checked(&longer);
}
#[test]
fn dependencies_are_additive_and_cannot_create_cycles_or_dangling_links() {
    let chart = Schedule::read(BUILD).unwrap();
    assert!(chart.attach(BUILD, 3, 0, Link::After).is_err());
    assert!(chart.attach(BUILD, 0, 1, Link::After).is_err());
    assert!(!chart.can_remove(0) && chart.can_remove(3));
    let after = chart.attach(BUILD, 2, 1, Link::After).unwrap();
    assert_eq!(after, BUILD.replace("after pins", "after pins case"));
    let next = checked(&after);
    assert_eq!(next.jobs[1].times.start, chart.jobs[2].times.finish);
    assert_eq!(next.detach(&after, 1, "case", Link::After).unwrap(), BUILD);
    let split = chart.detach(BUILD, 1, "pins", Link::After).unwrap();
    assert_eq!(split, BUILD.replace("after pins", "2026-08-04"));
    checked(&split);
}
#[test]
fn implied_starts_flags_milestones_and_exclusions_survive_token_edits() {
    let s = "gantt\ndateFormat YYYY-MM-DD\nexcludes weekends\n    %% schedule\n    A : done, 2026-06-05, 2d\n    B :3d\n    C :milestone, c1, after task2, 0d\n";
    let chart = checked(s);
    assert_eq!(chart.jobs[0].times.finish.date().to_string(), "2026-06-09");
    assert!(chart.jobs[0].resizeable(&chart.calendar));
    assert!(!chart.jobs[2].resizeable(&chart.calendar));
    assert_eq!(
        chart.jobs[0].status(s, "active"),
        s.replace("done", "active")
    );
    let b = chart.detach(s, 1, "task1", Link::After).unwrap();
    assert_eq!(b, s.replace(":3d", ":2026-06-09, 3d"));
    let c = checked(&b);
    let active = c.jobs[1].status(&b, "active");
    assert_eq!(checked(&active).jobs[1].status(&active, "active"), b);
}
#[test]
fn fixed_end_shifts_and_new_sections_keep_authored_data() {
    let s = "gantt\n  title Release\n  Plan :p, 2026-10-29, 2026-11-04\n";
    let mut chart = Schedule::read(s).unwrap();
    let next = chart.jobs[0]
        .retime(s, &chart.calendar, Edge::Move, 3 * DAY)
        .unwrap();
    assert!(next.ends_with("2026-11-01, 2026-11-07\n"));
    checked(&next);
    let mut view = View::default();
    chart.make_section = true;
    chart.section = "Résumé".into();
    chart.new_name = "New task".into();
    let new = chart.create(s, &mut view, "2026-11-04", "7d").unwrap();
    assert_eq!(
        new,
        format!("{s}  section Résumé\n  New task :work2, 2026-11-04, 7d\n")
    );
    let data = checked(&new);
    assert_eq!(data.jobs[1].task.id, view.focus.unwrap());
    assert_eq!(data.jobs[1].task.section, "Résumé");
}
const HOURS: &str = include_str!("../../../../../../docs/examples/diagrams/shift-handoff.mermaid");
const RELEASE: &str =
    include_str!("../../../../../../docs/examples/diagrams/spring-release.mermaid");

#[test]
fn hourly_shift_preserves_units_and_minute_precision() {
    let chart = checked(HOURS);
    let cal = &chart.calendar;
    assert!(cal.clock);
    assert_eq!(elapsed(chart.first, chart.last), 270 * MINUTE);
    assert_eq!(cal.write(chart.last).as_deref(), Some("2026-04-08 22:30"));
    let moved = chart.jobs[0]
        .retime(HOURS, cal, Edge::Move, 15 * MINUTE)
        .unwrap();
    assert_eq!(moved, HOURS.replace("18:00", "18:15"));
    let after = checked(&moved);
    assert_eq!(elapsed(chart.last, after.last), 15 * MINUTE);
    let trimmed = chart.jobs[0]
        .retime(HOURS, cal, Edge::Start, 15 * MINUTE)
        .unwrap();
    assert_eq!(trimmed, HOURS.replace("18:00, 1h", "18:15, 45m"));
    assert_eq!(checked(&trimmed).last, chart.last);
    let longer = chart.jobs[1]
        .retime(HOURS, cal, Edge::Finish, 30 * MINUTE)
        .unwrap();
    assert_eq!(longer, HOURS.replace("90m", "120m"));
    assert_eq!(elapsed(chart.last, checked(&longer).last), 30 * MINUTE);
    assert!(
        chart.jobs[1]
            .retime(HOURS, cal, Edge::Move, 15 * MINUTE)
            .is_none()
    );
    let freeze = chart.detach(HOURS, 2, "warm", Link::After).unwrap();
    assert_eq!(freeze, HOURS.replace("after warm", "2026-04-08 20:30"));
    assert_eq!(checked(&freeze).last, chart.last);
}

#[test]
fn exclusions_and_long_multi_parent_chains_are_resolved_by_mermaid() {
    let chart = checked(RELEASE);
    let cal = &chart.calendar;
    let root = &chart.jobs[0];
    assert_eq!(root.times.finish.date().to_string(), "2026-04-09");
    assert!(cal.excluded(shift(chart.first, DAY).unwrap().date()));
    assert!(!cal.excluded(shift(chart.first, 3 * DAY).unwrap().date()));
    let resized = root.retime(RELEASE, cal, Edge::Finish, 15 * DAY).unwrap();
    assert_eq!(resized, RELEASE.replacen("4d", "19d", 1));
    let after = checked(&resized);
    assert!(after.last > chart.last);
    assert_eq!(after.jobs[6].times.start, after.jobs[5].times.finish);
    assert_eq!(after.jobs[3].times, chart.jobs[3].times);
    assert!(root.retime(RELEASE, cal, Edge::Start, DAY).is_none());
}

#[test]
fn after_until_and_id_updates_touch_only_exact_references() {
    let s = "gantt\r\n  %% a and aa\r\n  Setup :a, 2026-02-01, 2d\r\n  Later :aa, 2026-02-11, 1d\r\n  Middle :m, after a, until aa\r\n  Finish :f, after aa   a m, 2d\r\n";
    let chart = checked(s);
    let new = chart.rename_id(s, 0, "warm-up").unwrap();
    assert_eq!(
        new,
        s.replace(":a,", ":warm-up,")
            .replace("after a,", "after warm-up,")
            .replace("   a m", "   warm-up m")
    );
    assert_eq!(checked(&new).last, chart.last);
    assert!(chart.rename_id(s, 0, "aa").is_none());
    assert!(chart.rename_id(s, 0, "active").is_none());
    let renamed = chart.rename_id(s, 1, "prep").unwrap();
    assert_eq!(
        renamed,
        s.replace("aa, 2026", "prep, 2026")
            .replace("until aa", "until prep")
            .replace("after aa", "after prep")
    );
    let detached = chart.detach(s, 2, "aa", Link::Until).unwrap();
    assert_eq!(detached, s.replace("until aa", "2026-02-11"));
    let frozen = checked(&detached);
    assert_eq!(frozen.jobs[2].times, chart.jobs[2].times);
    assert_eq!(frozen.attach(&detached, 1, 2, Link::Until).unwrap(), s);
    assert!(chart.attach(s, 3, 0, Link::Until).is_err());
}

#[test]
fn custom_dates_round_trip_without_forcing_an_iso_rewrite() {
    let s = "gantt\ndateFormat DD/MM/YYYY\ninclusiveEndDates\nA :a, 05/06/2026, 09/06/2026\nB :b, after a, 2d\n";
    let chart = checked(s);
    let cal = &chart.calendar;
    assert_eq!(
        cal.write(chart.jobs[1].times.start).as_deref(),
        Some("10/06/2026")
    );
    let changed = chart.jobs[0].retime(s, cal, Edge::Move, -DAY).unwrap();
    assert_eq!(
        changed,
        s.replace("05/06", "04/06").replace("09/06", "08/06")
    );
    assert_eq!(elapsed(checked(&changed).last, chart.last), DAY);
    assert!(cal.parse("02/30/2026").is_none());
}

#[test]
fn section_insert_duplicate_and_reorder_keep_lines_and_task_identity() {
    let s = BUILD.replace('\n', "\r\n");
    let mut chart = checked(&s);
    chart.new_name = "Verify connectors".into();
    chart.destination = Some(0);
    let mut view = View::default();
    let created = chart.create(&s, &mut view, "2026-08-10", "3d").unwrap();
    assert_eq!(
        created,
        s.replace(
            "    section Enclosure",
            "    Verify connectors :work5, 2026-08-10, 3d\r\n    section Enclosure"
        )
    );
    let result = checked(&created);
    assert_eq!(result.jobs[2].task.section_index, Some(0));
    let duplicate = chart.duplicate(&s, 1, &mut view).unwrap();
    assert_eq!(
        duplicate,
        s.replace(
            "    section Enclosure",
            "    Route board copy   :active, work5, after pins, 5d\r\n    section Enclosure"
        )
    );
    assert_eq!(checked(&duplicate).jobs[2].times, chart.jobs[1].times);
    let moved = chart.move_task(&s, 2, chart.sections[0].insert_at).unwrap();
    let data = checked(&moved);
    assert_eq!(data.jobs[2].task.section_index, Some(0));
    assert_eq!(data.last, chart.last);
    assert_eq!(
        data.move_task(&moved, 2, data.jobs[3].line.start).unwrap(),
        s
    );
    let next = chart.successor(&s, &mut view, 0).unwrap();
    assert!(next.contains("    Verify connectors :work5, after pins, 2d\r\n"));
    assert_eq!(
        checked(&next).jobs[1].times.start,
        chart.jobs[0].times.finish
    );
}

#[test]
fn implicit_dependents_never_change_predecessor_behind_the_users_back() {
    let s = "gantt\n  A :a, 2026-06-01, 2d\n  B :1d\n  C :c, after task1, 3d\n";
    let chart = checked(s);
    let mut view = View::default();
    assert!(chart.successor(s, &mut view, 0).is_none());
    assert!(chart.duplicate(s, 0, &mut view).is_none());
    assert!(chart.move_task(s, 2, chart.jobs[1].line.start).is_err());
    assert!(chart.move_task(s, 0, s.len()).is_err());
    assert!(chart.can_remove(2));
    assert!(!chart.can_remove(0));
    assert!(!chart.can_remove(1));
    let renamed = chart.rename_id(s, 0, "start").unwrap();
    assert_eq!(renamed, s.replace(":a,", ":start,"));
    assert_eq!(checked(&renamed).last, chart.last);
}

#[test]
fn late_vertical_markers_preserve_source_order() {
    let s =
        "gantt\n  A :a, 2026-08-01, 2d\n  Gate :vert, cut, 2026-08-02, 0d\n  B :b, after a, 2d\n";
    let chart = checked(s);
    assert!(chart.jobs[1].task.vert);
    assert_eq!(&s[chart.jobs[1].name.clone()], "Gate");
    assert_eq!(&s[chart.jobs[2].name.clone()], "B");
}
#[test]
fn time_only_formats_never_show_or_write_the_native_epoch() {
    let s = "gantt\ndateFormat HH:mm\nA :a, 08:30, 30m\nB :b, after a, 2h\n";
    let chart = checked(s);
    assert_eq!(
        chart.calendar.range(chart.first, chart.last),
        "08:30 – 11:00"
    );
    let move_half_hour = chart.jobs[0]
        .retime(s, &chart.calendar, Edge::Move, 30 * MINUTE)
        .unwrap();
    assert_eq!(move_half_hour, s.replace("08:30", "09:00"));
    let next = checked(&move_half_hour);
    assert_eq!(next.calendar.describe(next.last), "11:30");
    assert!(
        chart.jobs[0]
            .retime(s, &chart.calendar, Edge::Move, 16 * HOUR)
            .is_none()
    );
    assert_eq!(
        chart.detach(s, 1, "a", Link::After).unwrap(),
        s.replace("after a", "09:00")
    );
}

#[test]
fn calendar_inclusions_override_custom_weekends_and_workday_names() {
    let s = "gantt\ndateFormat YYYY-MM-DD\nweekend friday\nexcludes weekends, monday, 2026-06-09\nincludes 2026-06-05\nA :a, 2026-06-04, 2d\n";
    let chart = Schedule::read(s).unwrap();
    let off = |n| {
        chart
            .calendar
            .excluded(shift(chart.first, n * DAY).unwrap().date())
    };
    assert!(!off(1));
    assert!(off(2));
    assert!(!off(3));
    assert!(off(4));
    assert!(off(5));
}

#[test]
fn precision_limits_and_reserved_labels_refuse_lossy_edits() {
    let s = "gantt\n    A :a, 2026-06-04, 2h\n    B :b, after a, 1d\n";
    let chart = checked(s);
    assert!(chart.detach(s, 1, "a", Link::After).is_none());
    for invalid in [
        "",
        ":2d",
        "Title releases",
        "section Build",
        "click target",
        "%% hidden",
        "A;B",
    ] {
        assert!(!edits::task_name(invalid), "{invalid}");
    }
    assert!(edits::task_name("Debug (A & B), phase 3"));
    for invalid in ["", "-1d", "1dd", "1.2.3w", "1e3s", "2d, a", "99999999M"] {
        assert!(duration_parts(invalid).is_none(), "{invalid}");
    }
    assert_eq!(duration_ms("1.5h"), Some((90 * MINUTE, HOUR)));
}
#[test]
fn calendar_toggles_use_real_workdays_and_leave_comments_intact() {
    use work::Rule;
    let src = BUILD.replace('\n', "\r\n");
    let chart = checked(&src);
    for (tag, rule) in [
        ("excludes weekends", Rule::Skip("weekends")),
        ("inclusiveEndDates", Rule::Inclusive),
        ("topAxis", Rule::Top),
    ] {
        let edited = chart.calendar_edit(&src, rule).unwrap();
        assert_eq!(
            edited,
            src.replace("YYYY-MM-DD\r\n", &format!("YYYY-MM-DD\r\n    {tag}\r\n"))
        );
        let result = checked(&edited);
        assert_eq!(result.calendar_edit(&edited, rule).unwrap(), src);
        if tag == "excludes weekends" {
            assert!(result.jobs[1].times.start > chart.jobs[1].times.start);
        }
    }
    let mixed = BUILD.replace(
        "YYYY-MM-DD\n",
        "YYYY-MM-DD\n    %% excludes monday\n    excludes weekends, monday, 2026-08-03\n",
    );
    let chart = checked(&mixed);
    let weekdays = chart.calendar_edit(&mixed, Rule::Skip("monday")).unwrap();
    assert_eq!(weekdays, mixed.replace(", monday,", ","));
    let friday = checked(&weekdays)
        .calendar_edit(&weekdays, Rule::Weekend)
        .unwrap();
    let changed = checked(&friday);
    assert_eq!(changed.calendar.weekend, 5);
    let sat = changed.calendar_edit(&friday, Rule::Weekend).unwrap();
    assert_eq!(sat, friday.replace("weekend friday", "weekend saturday"));
    assert_eq!(checked(&sat).calendar.weekend, 6);
    let repeated = mixed.replace(", monday,", ", monday, MONDAY,");
    assert!(
        checked(&repeated)
            .calendar_edit(&repeated, Rule::Skip("monday"))
            .is_none()
    );
}

#[test]
fn switching_marker_type_keeps_dates_flags_and_successors() {
    let s = "gantt\n    Setup :x, 2026-06-01, 2d\n    Review :crit, milestone, g, after x, 0d\n    Wrap :w, after g, 3d\n";
    let chart = checked(s);
    let marker = chart.jobs[1].status(s, "vert");
    assert_eq!(marker, s.replace("milestone", "vert"));
    let result = checked(&marker);
    assert!(result.jobs[1].task.vert);
    assert!(result.jobs[1].valid_length("0m"));
    assert!(chart.jobs[1].valid_length("0d"));
    assert!(!chart.jobs[0].valid_length("0d"));
    assert!(chart.jobs[0].valid_length("0.25h"));
    assert!(!result.jobs[1].resizeable(&result.calendar));
    assert_eq!(result.jobs[2].times, chart.jobs[2].times);
    assert_eq!(result.jobs[1].status(&marker, "milestone"), s);
}
#[test]
fn a_bare_gantt_header_can_accept_a_first_explicit_task() {
    for s in ["gantt\n", "gantt"] {
        let mut chart = Schedule::read(s).unwrap();
        assert!(chart.calendar.writable());
        chart.new_name = "Review".into();
        let edited = chart
            .create(s, &mut View::default(), "2026-08-01", "2d")
            .unwrap();
        let first = checked(&edited);
        assert_eq!(first.jobs[0].label(), "Review");
        assert_eq!(
            first.calendar.write(first.first).as_deref(),
            Some("2026-08-01")
        );
    }
}

#[test]
fn native_timestamp_start_and_end_units_survive_a_move() {
    for (code, initial, expected) in [
        ("x", "3600000, 7200000", "7200000, 10800000"),
        ("X", "3600000, 7200", "7200000, 10800"),
    ] {
        let s = format!("gantt\ndateFormat {code}\nA :a, {initial}\nB :b, after a, 1h\n");
        let chart = checked(&s);
        assert_eq!(elapsed(chart.first, chart.last), 2 * HOUR);
        let moved = chart.jobs[0]
            .retime(&s, &chart.calendar, Edge::Move, HOUR)
            .unwrap();
        assert_eq!(moved, s.replace(initial, expected));
        let after = checked(&moved);
        assert_eq!(elapsed(chart.last, after.last), HOUR);
    }
}

#[test]
fn a_longer_predecessor_cannot_push_the_start_past_a_fixed_deadline() {
    let s = "gantt\nA :a, 2026-04-02, 2d\nB :b, after a, 2026-04-08\n";
    let chart = checked(s);
    let edit = chart.jobs[0]
        .retime(s, &chart.calendar, Edge::Finish, 5 * DAY)
        .unwrap();
    assert!(Schedule::read(&edit).is_err());
}
#[test]
fn zoom_task_frames_short_work_without_losing_the_whole_plan() {
    let s = "gantt\nA :a, 2026-01-01, 1d\nB :b, after a, 2y\n";
    let mut chart = Schedule::read(s).unwrap();
    let mut view = View::default();
    chart.zoom_task(&mut view, 0);
    assert!((11..=13).contains(&view.steps));
    assert_eq!(chart.scroll_to, Some(0));
    chart.zoom_task(&mut view, 1);
    assert_eq!(view.steps, 0);
    assert_eq!(chart.scroll_to, Some(1));
}
#[test]
fn combined_flags_and_centered_milestone_have_one_shared_caption() {
    let s = "gantt\ndateFormat HH:mm\nHandoff :crit, active, milestone, h, 09:00, 2h\n";
    let chart = checked(s);
    let job = &chart.jobs[0];
    assert_eq!(chart.summary(job), "10:00");
    assert_eq!(job.badge, "Active · Critical · Milestone");
    let moved = job.status(s, "vert");
    let marker = checked(&moved);
    assert_eq!(marker.summary(&marker.jobs[0]), "09:00");
    assert_eq!(marker.jobs[0].badge, "Active · Critical · Marker");
}
#[test]
fn task_like_text_in_accessibility_descriptions_is_never_an_edit_target() {
    let notes = "accDescr {\r\n  excludes weekends\r\n  section Planning\r\n  A :a, 2026-09-02, 1d\r\n}\r\n";
    let actual = "  section Planning\r\n  A :a, 2026-09-02, 1d\r\n";
    let s = format!("gantt\r\n{notes}{actual}");
    let chart = checked(&s);
    assert_eq!(chart.jobs[0].line.start, s.rfind("  A :a").unwrap());
    assert_eq!(
        chart.sections[0].token.as_ref().unwrap().start,
        s.rfind("Planning").unwrap()
    );
    let edit = chart.jobs[0]
        .retime(&s, &chart.calendar, Edge::Move, DAY)
        .unwrap();
    assert_eq!(
        edit,
        format!("gantt\r\n{notes}{}", actual.replace("09-02", "09-03"))
    );
    checked(&edit);
    let weekends = chart
        .calendar_edit(&s, work::Rule::Skip("weekends"))
        .unwrap();
    assert!(weekends.contains(notes));
    assert_eq!(
        checked(&weekends)
            .calendar_edit(&weekends, work::Rule::Skip("weekends"))
            .unwrap(),
        s
    );
}
