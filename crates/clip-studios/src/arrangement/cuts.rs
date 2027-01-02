//! A splice marker selects hidden audio. Recovery always needs a separate
//! gesture, so placing the playhead near a splice cannot change the mix.
use super::{
    Studio,
    surface::{Axis, Ink, timecode},
};
use clip_timeline::{Clip, Id};
use egui::{ComboBox, Pos2, RichText, ScrollArea, Ui, pos2};

pub(super) fn markers(ui: &Ui, lane: Axis, c: &Clip, ink: Ink) {
    let p = ui.painter();
    for cut in &*c.cuts {
        let time = c.timeline_time(cut.at);
        let x = lane.x(time);
        if !(c.start..c.end()).contains(&time) || !lane.rect.x_range().contains(x) {
            continue;
        }
        let top = lane.rect.top() + 22.;
        p.vline(x, top..=lane.rect.bottom() - 2., (1.5, ink.red));
        p.circle_filled(pos2(x, top), 3., ink.red);
    }
}

pub(super) fn hit(c: &Clip, lane: Axis, pos: Pos2) -> Option<(Id, usize, f64)> {
    if pos.y < lane.rect.top() + 16. {
        return None;
    }
    c.cuts
        .iter()
        .enumerate()
        .filter_map(|(i, cut)| {
            let time = c.timeline_time(cut.at);
            let distance = (lane.x(time) - pos.x).abs();
            (distance <= 4. && (c.start..c.end()).contains(&time)).then_some((distance, i, time))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i, time)| (c.id, i, time))
}

impl Studio {
    pub(super) fn cut_controls(&mut self, ui: &mut Ui, c: &Clip, ink: Ink) {
        if c.cuts.is_empty() {
            return;
        }
        let mut index = self
            .cut_choice
            .filter(|&(id, i)| id == c.id && i < c.cuts.len())
            .map_or(0, |(_, i)| i);
        let title = |i: usize| {
            let cut = &c.cuts[i];
            let at = timecode(c.timeline_time(cut.at));
            format!("Cut {}   ·   {at}   ·   {:.3} s", i + 1, cut.duration(c))
        };
        ui.separator();
        if c.cuts.len() == 1 {
            ui.label(RichText::new(title(0)).color(ink.red));
        } else {
            let old = index;
            ComboBox::from_id_salt(("cut-lines", c.id))
                .selected_text(title(index))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    ScrollArea::vertical().max_height(188.).show_rows(
                        ui,
                        ui.spacing().interact_size.y,
                        c.cuts.len(),
                        |ui, range| {
                            for i in range {
                                ui.selectable_value(&mut index, i, title(i));
                            }
                        },
                    );
                });
            if old != index {
                self.cut_choice = Some((c.id, index));
                self.seek(c.timeline_time(c.cuts[index].at));
            }
        }
        let cut = &c.cuts[index];
        let at = c.timeline_time(cut.at);
        if !cut.name().is_empty() && cut.name() != c.name {
            ui.add(egui::Label::new(cut.name()).truncate());
        }
        if !(c.start..c.end()).contains(&at) {
            ui.small("Outside the trimmed region");
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Restore")
                .on_hover_text("Insert the cut here if there is room. Other regions stay put.")
                .clicked()
            {
                let restored = self.doc.edit().project.restore_cut(c.id, index);
                self.show_cut(restored, at);
            }
            if ui
                .button("Extract to muted track")
                .on_hover_text(
                    "Make a separate editable copy. Leave the cut and original region intact.",
                )
                .clicked()
            {
                let copy = self.doc.edit().project.extract_cut(c.id, index);
                self.show_cut(copy, at);
            }
        });
        ui.separator();
    }
    fn show_cut(&mut self, outcome: Result<(Id, Id), String>, at: f64) {
        match outcome {
            Ok((row, clip)) => {
                self.select_track(row);
                self.clip = Some(clip);
                self.selection = None;
                self.cut_choice = None;
                self.seek(at);
            }
            Err(message) => self.warning = Some(message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::audacity;
    use egui::Rect;

    #[test]
    fn splice_ignores_the_header_and_extraction_is_a_single_undo_step() {
        let xml=br#"<project rate="48000"><wavetrack>
            <waveclip name="Visible" offset="2"><sequence numsamples="48000"><waveblock start="0" blockid="-48000"/></sequence>
            <waveclip offset="0.5"><sequence numsamples="2400"><waveblock start="0" blockid="-2400"/></sequence></waveclip>
            </waveclip></wavetrack></project>"#;
        let cancel = false.into();
        let root = audacity::legacy(xml, &cancel).unwrap();
        let data = audacity::load_legacy(&root, "cut", &cancel, |_| panic!("silent")).unwrap();
        let clip = &data.project.tracks[0].clips[0];
        let axis = Axis {
            rect: Rect::from_min_max(pos2(50., 40.), pos2(450., 180.)),
            left: 1.,
            zoom: 100.,
        };
        assert_eq!(hit(clip, axis, pos2(200., 44.)), None);
        assert_eq!(hit(clip, axis, pos2(211., 84.)), None);
        let (id, index, at) = hit(clip, axis, pos2(202., 84.)).unwrap();
        assert_eq!((id, at), (clip.id, 2.5));
        let mut studio = Studio::new(data, None, None);
        let copy = studio.doc.edit().project.extract_cut(id, index);
        studio.show_cut(copy, at);
        studio.doc.finish().unwrap();
        let project = studio.doc.project();
        assert_eq!(project.tracks.len(), 2);
        assert!(project.tracks[1].mute);
        assert_eq!(studio.cursor, at);
        assert_eq!(studio.clip, Some(project.tracks[1].clips[0].id));
        studio.doc.undo();
        assert_eq!(studio.doc.project().tracks.len(), 1);
        assert_eq!(studio.doc.project().clip(id).unwrap().cuts.len(), 1);
    }
}
