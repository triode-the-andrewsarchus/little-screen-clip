use super::{Binding, History, KeymapDoc, Layer, MacroDef, MacroStep, Snapshot, qmk_to_spec};
use crate::tools::hardware::keys::formats::{parse_qmk_binding, validate_import_binding_budget};
use std::collections::HashMap;

impl KeymapDoc {
    pub fn duplicate_layer(
        &mut self,
        index: usize,
        history: &mut History,
    ) -> Result<usize, String> {
        validate_import_binding_budget(self.layers.len() + 1, self.board.keys.len())?;
        let Some(source) = self.layers.get(index) else {
            return Err("Select a layer to duplicate.".into());
        };
        let mut copy = source.clone();
        copy.name.push_str(" copy");
        let next = index + 1;
        let mut edited = Snapshot::capture(self);
        edited.layers.insert(next, copy);
        if next < self.layers.len() {
            edited.remap_layers(LayerEdit::Insert(next as u8))?;
        }
        edited.swap_with(self);
        history.push_snapshot(&self.board, edited);
        Ok(next)
    }

    pub fn delete_layer(&mut self, index: usize, history: &mut History) -> Result<usize, String> {
        if index == 0 {
            return Err("The base layer supplies transparent keys and cannot be deleted.".into());
        }
        if index >= self.layers.len() {
            return Err("Select a layer to delete.".into());
        }
        let mut edited = Snapshot::capture(self);
        edited.layers.remove(index);
        edited.remap_layers(LayerEdit::Delete(index as u8))?;
        edited.swap_with(self);
        history.push_snapshot(&self.board, edited);
        Ok(index.min(self.layers.len() - 1))
    }
}

#[derive(Clone, Copy)]
enum LayerEdit {
    Insert(u8),
    Delete(u8),
}

impl LayerEdit {
    fn remap(self, layer: &mut u8) -> Result<(), String> {
        match self {
            Self::Insert(at) if *layer >= at => {
                *layer = layer.checked_add(1).ok_or("Layer number exceeds 255.")?;
            }
            Self::Delete(at) if *layer == at => {
                return Err(format!(
                    "Layer {at} is still referenced. Change that reference before deleting it."
                ));
            }
            Self::Delete(at) if *layer > at => *layer -= 1,
            _ => (),
        }
        Ok(())
    }

    fn binding(self, binding: &mut Binding) -> Result<(), String> {
        if let Some(target) = binding.layer_target_mut() {
            self.remap(target)?;
        }
        match binding {
            Binding::Raw { label, .. } => Err(format!(
                "Cannot verify layer references in the raw binding {label}. Replace it with a defined action before changing layer indices."
            )),
            Binding::Key(key)
            | Binding::KeyToggle(key)
            | Binding::ModTap { tap: key, .. }
            | Binding::LayerTap { tap: key, .. }
            | Binding::Modified { key, .. } => self.keycode(key),
            _ => Ok(()),
        }
    }

    fn keycode(self, keycode: &mut String) -> Result<(), String> {
        if qmk_to_spec(keycode).is_some() {
            return Ok(());
        }
        let mut parsed = parse_qmk_binding(keycode, &HashMap::new());
        let has_opaque_input = match &parsed {
            Binding::Raw { .. } => true,
            Binding::LayerTap { tap, .. }
            | Binding::ModTap { tap, .. }
            | Binding::Modified { key: tap, .. } => {
                qmk_to_spec(tap).is_none() && !matches!(tap.as_str(), "KC_NO" | "KC_TRNS")
            }
            _ => false,
        };
        if has_opaque_input {
            return Err(format!(
                "Cannot verify layer references in keycode {keycode}."
            ));
        }
        if let Some(layer) = parsed.layer_target_mut() {
            let original = *layer;
            self.remap(layer)?;
            if *layer != original
                && let Some((op, args)) = keycode.split_once('(')
                && let Some(end) = args.find([',', ')'])
            {
                // Preserve the original operator, including QMK's persistent default-layer action.
                let offset = op.len() + 1;
                let argument = &args[..end];
                let start = offset + argument.len() - argument.trim_start().len();
                let end = offset + argument.trim_end().len();
                keycode.replace_range(start..end, &layer.to_string());
            }
        }
        Ok(())
    }
}

impl Binding {
    fn layer_target_mut(&mut self) -> Option<&mut u8> {
        match self {
            Self::MomentaryLayer(layer)
            | Self::ToggleLayer(layer)
            | Self::ToLayer(layer)
            | Self::StickyLayer(layer)
            | Self::TapToggleLayer(layer)
            | Self::DefaultLayer(layer)
            | Self::LayerMod { layer, .. }
            | Self::LayerTap { layer, .. } => Some(layer),
            _ => None,
        }
    }
}

impl Snapshot {
    fn remap_layers(&mut self, edit: LayerEdit) -> Result<(), String> {
        for layer in &mut self.layers {
            remap_layer_inputs(layer, edit)?;
        }
        for combo in &mut self.combos {
            let remapped = combo
                .layers
                .iter_mut()
                .try_for_each(|layer| edit.remap(layer));
            remapped
                .and_then(|()| edit.binding(&mut combo.output))
                .map_err(|err| format!("Combo {}: {err}", combo.name))?;
        }
        for rule in &mut self.overrides {
            let remapped = rule
                .layers
                .iter_mut()
                .try_for_each(|layer| edit.remap(layer));
            remapped
                .and_then(|()| edit.keycode(&mut rule.trigger_key))
                .and_then(|()| edit.binding(&mut rule.replacement))
                .map_err(|err| format!("Override {}: {err}", rule.name))?;
        }
        for rule in &mut self.conditional_layers {
            let mut references = rule.if_layers.iter_mut().chain([&mut rule.then_layer]);
            references
                .try_for_each(|layer| edit.remap(layer))
                .map_err(|err| format!("Conditional layer {}: {err}", rule.name))?;
        }
        for dance in &mut self.tap_dances {
            for binding in [
                &mut dance.on_tap,
                &mut dance.on_hold,
                &mut dance.on_double_tap,
                &mut dance.on_tap_hold,
            ] {
                edit.binding(binding)
                    .map_err(|err| format!("Tap dance {}: {err}", dance.name))?;
            }
        }
        for definition in &mut self.macros {
            remap_macro_keycodes(definition, edit)?;
        }
        Ok(())
    }
}

fn remap_layer_inputs(layer: &mut Layer, edit: LayerEdit) -> Result<(), String> {
    for (index, binding) in layer.bindings.iter_mut().enumerate() {
        edit.binding(binding)
            .map_err(|err| format!("{} key #{index}: {err}", layer.name))?;
    }
    for (index, encoder) in layer.encoders.iter_mut().enumerate() {
        edit.binding(&mut encoder.cw)
            .and_then(|()| edit.binding(&mut encoder.ccw))
            .map_err(|err| format!("{} encoder #{index}: {err}", layer.name))?;
    }
    Ok(())
}

fn remap_macro_keycodes(definition: &mut MacroDef, edit: LayerEdit) -> Result<(), String> {
    for step in &mut definition.steps {
        if let MacroStep::Tap(key) | MacroStep::Down(key) | MacroStep::Up(key) = step {
            edit.keycode(key)
                .map_err(|err| format!("Macro {}: {err}", definition.name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::hardware::keys::{
        boards::BoardId,
        formats::{ImportOutcome, export_custom_json, import_auto},
        keymap::{Combo, ConditionalLayer, EncoderBinding, KeyOverride, TapDanceDef},
    };

    fn layer_targets(layer: u8) -> [Binding; 8] {
        [
            Binding::MomentaryLayer(layer),
            Binding::ToggleLayer(layer),
            Binding::ToLayer(layer),
            Binding::StickyLayer(layer),
            Binding::TapToggleLayer(layer),
            Binding::DefaultLayer(layer),
            Binding::LayerMod {
                layer,
                modifier: "LSFT".into(),
            },
            Binding::layer_tap(layer, "KC_A"),
        ]
    }

    #[test]
    fn duplicate_reindexes_layer_references_through_undo_and_export() {
        let mut doc = KeymapDoc::default_for(BoardId::Sofle.build());
        doc.layers.push(Layer {
            name: "Symbols".into(),
            bindings: vec![Binding::Trans; doc.board.keys.len()],
            encoders: vec![EncoderBinding::default(); doc.layers[0].encoders.len()],
        });
        doc.layers[0].bindings[..8].clone_from_slice(&layer_targets(2));
        doc.layers[0].encoders[0] = EncoderBinding {
            cw: Binding::ToLayer(2),
            ccw: Binding::StickyLayer(2),
        };
        doc.combos.push(Combo {
            name: "tap layer".into(),
            keys: vec![0, 1],
            output: Binding::ToggleLayer(2),
            layers: vec![2],
            timeout_ms: None,
        });
        doc.overrides.push(KeyOverride {
            name: "layer modifier".into(),
            trigger_mod: "LSFT".into(),
            trigger_key: "KC_A".into(),
            replacement: Binding::MomentaryLayer(2),
            layers: vec![2],
        });
        doc.conditional_layers.push(ConditionalLayer {
            name: "symbols rule".into(),
            if_layers: vec![1, 2],
            then_layer: 2,
        });
        doc.tap_dances.push(TapDanceDef {
            name: "dance".into(),
            on_tap: Binding::ToLayer(2),
            on_hold: Binding::MomentaryLayer(2),
            on_double_tap: Binding::None,
            on_tap_hold: Binding::DefaultLayer(2),
            tapping_term_ms: 200,
        });
        doc.macros.push(MacroDef {
            name: "persistent".into(),
            steps: vec![MacroStep::Tap("PDF( 2 )".into())],
        });
        let original = doc.clone();

        let mut history = History::default();
        assert_eq!(doc.duplicate_layer(0, &mut history), Ok(1));
        assert_eq!(doc.layers[3].name, "Symbols");
        for layer in &doc.layers[..2] {
            assert_eq!(layer.bindings[..8], layer_targets(3));
            assert_eq!(layer.encoders[0].cw, Binding::ToLayer(3));
            assert_eq!(layer.encoders[0].ccw, Binding::StickyLayer(3));
        }
        assert_eq!(doc.combos[0].output, Binding::ToggleLayer(3));
        assert_eq!(doc.combos[0].layers, [3]);
        assert_eq!(doc.overrides[0].replacement, Binding::MomentaryLayer(3));
        assert_eq!(doc.overrides[0].layers, [3]);
        assert_eq!(doc.conditional_layers[0].if_layers, [2, 3]);
        assert_eq!(doc.conditional_layers[0].then_layer, 3);
        assert_eq!(doc.tap_dances[0].on_tap, Binding::ToLayer(3));
        assert_eq!(doc.tap_dances[0].on_hold, Binding::MomentaryLayer(3));
        assert_eq!(doc.tap_dances[0].on_tap_hold, Binding::DefaultLayer(3));
        assert_eq!(doc.macros[0].steps, [MacroStep::Tap("PDF( 3 )".into())]);

        let exported = export_custom_json(&doc).unwrap();
        let ImportOutcome::Keymap(reopened, _) =
            import_auto("edited.json", &exported, &BoardId::Ansi104.build()).unwrap()
        else {
            panic!("custom export did not reopen as a keymap");
        };
        assert_eq!(export_custom_json(&reopened).unwrap(), exported);
        assert!(history.undo(&mut doc));
        assert_eq!(doc, original);
        assert!(history.redo(&mut doc));
        assert_eq!(export_custom_json(&doc).unwrap(), exported);
        assert_eq!(doc.delete_layer(1, &mut history), Ok(1));
        assert_eq!(doc, original);
    }

    #[test]
    fn delete_referenced_layer_preserves_document_and_history() {
        let mut doc = KeymapDoc::default_for(BoardId::FerrisSweep.build());
        doc.overrides.push(KeyOverride {
            name: "scoped".into(),
            trigger_mod: "LSFT".into(),
            trigger_key: "KC_A".into(),
            replacement: Binding::Key("KC_B".into()),
            layers: vec![1],
        });
        let original = doc.clone();
        let mut history = History::default();
        let error = doc.delete_layer(1, &mut history).unwrap_err();
        assert!(error.contains("Override scoped: Layer 1"));
        assert_eq!(doc, original);
        assert_eq!(history.revision(), 0);
        assert!(!history.can_undo());
    }
}
