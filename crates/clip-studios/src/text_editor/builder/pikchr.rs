//! A Pikchr figure is edited on top of the worker's native output.
//! Store only the lexical model and references into its immutable source.
use super::*;
use crate::diagram_preview::NativeFrame;
use canvas::View;
use clip_diagrams::diagram::pikchr::{self as engine, Class, Kw, Token};
use drawing::{
    Inspector,
    measure::{Dimension, Point},
    plane::{Element, Plane, Sheet, coord, decimal},
};
use egui::{Color32, Pos2};
use source::Item;

mod edit;
mod panel;
mod paper;
mod source;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Default)]
enum Tool {
    #[default]
    Select,
    Connect,
    Shape,
    Line,
}

#[derive(Default)]
pub(super) struct Figure {
    items: Vec<Item>,
    flow: bool,
    names: Vec<String>,
    selected: Option<usize>,
    input: drawing::plane::Interaction<Tool, paper::Drag>,
    note: Option<&'static str>,
    form: panel::Form,
    add: panel::Add,
}

impl Figure {
    pub fn cancel(&mut self) {
        self.input.cancel();
        self.note = None;
    }

    fn select(&mut self, s: &str, i: Option<usize>) {
        self.cancel();
        self.note = None;
        self.selected = i;
        self.form = i
            .map(|i| panel::Form::read(s, &self.items[i]))
            .unwrap_or_default();
    }

    pub fn selection(&self) -> Option<canvas::Pick> {
        let i = self.selected?;
        Some(if self.items[i].line() {
            canvas::Pick::Link(i)
        } else {
            i.into()
        })
    }
}
