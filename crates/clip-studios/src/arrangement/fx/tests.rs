use super::*;
use catalog::Add;
use clip_timeline::{Curve, audacity::Builtin, effects::modulation::Target};

#[test]
fn stock_recipes_and_native_shortcuts_all_create_valid_editable_inserts() {
    let mut s = Studio::blank(Default::default());
    let id = s.track.unwrap();
    for (n, add) in Builtin::ALL
        .into_iter()
        .map(Add::Builtin)
        .chain([Add::Tremolo, Add::Follow, Add::Native(Unit::graphic())])
        .enumerate()
    {
        s.fx_create(id, add);
        s.doc.finish().unwrap();
        let rack = find(s.doc.project(), id).unwrap();
        assert!(rack.valid());
        assert_eq!(s.fx.focus, Some((id, n)));
    }
    let rack = find(s.doc.project(), id).unwrap();
    assert_eq!(rack.sources.len(), 3);
    assert_eq!(rack.entries[7].links[0].target, Target::Amplitude);
    assert!(matches!(rack.sources[2], Source::Follower(_)));
    s.fx_create(0, Add::Native(Unit::eq([])));
    s.doc.finish().unwrap();
    s.fx.follow(s.doc.project(), Some(id));
    assert_eq!(s.fx.focus, Some((0, 0)));
    s.doc.undo();
    s.fx.follow(s.doc.project(), Some(id));
    assert!(s.fx.focus.is_none());
}

#[test]
fn source_removal_and_undo_keep_all_insert_links_and_the_lane_bound() {
    let mut s = Studio::blank(Default::default());
    let id = s.track.unwrap();
    s.fx_create(id, Add::Tremolo);
    s.fx_create(id, Add::Follow);
    let r = s.fx_rack(id).unwrap();
    r.sources.push(Source::Envelope(Curve::default()));
    for entry in &mut r.entries {
        entry.map(2, Target::Gain, -6.);
    }
    s.doc.finish().unwrap();
    s.automation = Automation::Modulator(id, 2);
    let prior = find(s.doc.project(), id).unwrap().clone();
    let edit = Edit {
        item: prior.entries[1].clone(),
        key: None,
        source: Some(SourceChange::Remove(0)),
    };
    s.apply_fx((id, 1), edit);
    s.doc.finish().unwrap();
    let current = find(s.doc.project(), id).unwrap();
    assert!(s.automation == Automation::Modulator(id, 1));
    assert_eq!(current.entries[0].links.len(), 1);
    assert_eq!(current.entries[1].links[0].source, 0);
    assert!(
        current
            .entries
            .iter()
            .all(|e| e.links.last().unwrap().source == 1)
    );
    s.doc.undo();
    assert_eq!(find(s.doc.project(), id), Some(&prior));
    s.reconcile();
    assert!(s.automation == Automation::Off);
}

#[test]
fn pinned_focus_survives_selection_and_unpinned_focus_follows_or_closes() {
    let mut s = Studio::blank(Default::default());
    let id = s.track.unwrap();
    let next = s.doc.project().tracks[1].id;
    s.fx_create(next, Add::Tremolo);
    s.fx_create(id, Add::Tremolo);
    s.fx_create(id, Add::Follow);
    s.fx.pinned = true;
    s.fx.follow(s.doc.project(), Some(next));
    assert_eq!(s.fx.focus, Some((id, 1)));
    s.fx.pinned = false;
    s.fx.follow(s.doc.project(), Some(next));
    assert_eq!(s.fx.focus, Some((next, 0)));
    s.fx_rack(id).unwrap().entries.clear();
    s.fx.follow(s.doc.project(), Some(id));
    assert_eq!(s.fx.focus, None);
}
