//! Bounded text transactions over the preserving document record APIs.
use super::*;
mod placement;
mod wrapping;
const LABEL_FILL: f64 = 0.92;

#[derive(Clone, Debug)]
pub struct TextCreation {
    pub id: String,
    pub position: [f64; 2],
    pub content: TextContent,
    pub font: TextStyle,
    pub style: Style,
    pub container: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub family: i32,
    pub size: f64,
    pub line_height: f64,
    pub align: TextAlign,
    pub vertical: VerticalAlign,
}
impl Default for TextStyle {
    fn default() -> Self {
        Self {
            family: 5,
            size: 24.0,
            line_height: 1.25,
            align: TextAlign::Left,
            vertical: VerticalAlign::Top,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TextInfo {
    pub id: String,
    pub text: String,
    pub font: TextStyle,
    /// Soft line breaks in the drawing are separate from authored line breaks.
    pub wrapped: bool,
}

impl Scene {
    /// Resolves a text element or the one reciprocal label of a selected box.
    pub fn text_info(&self, id: &str) -> Result<Option<TextInfo>, Error> {
        let item = self.editable_item(id)?;
        let values = elements(&self.document)?;
        let text = if item.kind == Kind::Text {
            Some(item)
        } else {
            let labels: Vec<_> = self
                .items
                .iter()
                .filter(|label| {
                    label.kind == Kind::Text
                        && values[label.index]
                            .get("containerId")
                            .and_then(Value::as_str)
                            == Some(id)
                })
                .collect();
            if labels.len() > 1 {
                return Err(invalid("Multiple bound labels need source editing"));
            }
            labels.first().copied()
        };
        let Some(text) = text else {
            return Ok(None);
        };
        let owner = self.text_container(text)?;
        let value = &values[text.index];
        let display = value
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Text content is invalid"))?;
        let original = value
            .get("originalText")
            .and_then(Value::as_str)
            .unwrap_or(display);
        let wrapped = display != original;
        if wrapped && !owner.is_some_and(Item::is_shape) {
            return Err(invalid("Use Source for wrapped text outside a shape."));
        }
        wrapping::validate(original, display)?;
        Ok(Some(TextInfo {
            id: text.id.clone(),
            text: original.into(),
            font: text_style(value)?,
            wrapped,
        }))
    }

    pub(super) fn editable_item(&self, id: &str) -> Result<&Item, Error> {
        let item = self
            .items
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| invalid("The element no longer exists"))?;
        if item.locked {
            return Err(invalid("The selected element is locked"));
        }
        Ok(item)
    }

    pub(super) fn text_container(&self, text: &Item) -> Result<Option<&Item>, Error> {
        if text.locked {
            return Err(invalid("Locked text needs source editing"));
        }
        let values = elements(&self.document)?;
        let Some(id) = values[text.index]
            .get("containerId")
            .filter(|value| !value.is_null())
        else {
            return Ok(None);
        };
        let id = id
            .as_str()
            .ok_or_else(|| invalid("Invalid text container binding"))?;
        let container = self.editable_item(id)?;
        self.label_target(container)?;
        if text.bounds.angle != 0. && text.bounds.angle != container.bounds.angle {
            return Err(invalid(
                "The label and its container use different angles. Check them in Source.",
            ));
        }
        let reciprocal = values[container.index]
            .get("boundElements")
            .and_then(Value::as_array)
            .is_some_and(|entries| {
                entries
                    .iter()
                    .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("text"))
                    .map(|entry| entry.get("id").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    == [Some(text.id.as_str())]
            });
        if !reciprocal {
            return Err(invalid(
                "Text/container bindings must agree before graphical editing",
            ));
        }
        Ok(Some(container))
    }

    pub(super) fn replace_text(
        &self,
        document: &mut Document,
        id: &str,
        content: TextContent,
        font: Option<TextStyle>,
        center: bool,
    ) -> Result<(), Error> {
        let item = self.editable_item(id)?;
        if item.kind != Kind::Text {
            return Err(invalid("Select a text element or its label"));
        }
        let info = self
            .text_info(id)?
            .ok_or_else(|| invalid("No editable text"))?;
        let [width, height] = validate_content(&content)?;
        let font = font.as_ref().unwrap_or(&info.font);
        validate_font(font)?;
        if info.text == content.original
            && info.wrapped == (content.original != content.display)
            && &info.font == font
            && !center
        {
            return Ok(());
        }
        let position =
            self.replacement_position(item, [width, height], &info.font, font, center)?;
        edit(document, item.index, |shape| {
            font.write(shape, Some(&info.font))?;
            shape.set_text_content(content)?;
            edits::set_position(shape, position)
        })
    }

    /// Deleting a caption leaves its owner and the rest of the group intact.
    pub(super) fn remove_label(&self, document: &mut Document, id: &str) -> Result<(), Error> {
        let text = self.editable_item(id)?;
        if text.kind != Kind::Text {
            return Err(invalid("Select a bound text element."));
        }
        let container = self
            .text_container(text)?
            .ok_or_else(|| invalid("Choose a label attached to an object."))?;
        let value = &elements(&self.document)?[container.index];
        edit(document, container.index, |shape| {
            edits::retain_links(shape, value, |other| other != id);
            Ok(())
        })?;
        edit(document, text.index, |shape| {
            shape.set_raw("isDeleted", json!(true));
            Ok(())
        })
    }

    pub(super) fn create_text(
        &self,
        document: &mut Document,
        creation: TextCreation,
    ) -> Result<(), Error> {
        let container = self.validate_creation(&creation)?;
        let mut shape = creation.element()?;
        if let Some(owner) = container
            && owner.bounds.angle != 0.
        {
            shape.set(element::ANGLE, Number::from_f64(owner.bounds.angle)?)?;
        }
        append(document, shape)?;
        if let Some(container) = container {
            edit(document, container.index, |shape| {
                let mut bound = shape
                    .as_object()
                    .get("boundElements")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                bound.push(json!({"id":creation.id,"type":"text"}));
                shape.set_raw("boundElements", json!(bound));
                Ok(())
            })?;
        }
        Ok(())
    }

    fn validate_creation(&self, creation: &TextCreation) -> Result<Option<&Item>, Error> {
        let size = validate_content(&creation.content)?;
        validate_font(&creation.font)?;
        let values = elements(&self.document)?;
        if values.len() >= MAX_ELEMENTS
            || creation.id.is_empty()
            || creation.id.len() > 128
            || values
                .iter()
                .any(|value| value.get("id").and_then(Value::as_str) == Some(&creation.id))
        {
            return Err(invalid(
                "New text needs an unused identity and space in the scene",
            ));
        }
        let bounds = Bounds {
            x: creation.position[0],
            y: creation.position[1],
            width: size[0],
            height: size[1],
            angle: 0.0,
        };
        if !bounds.valid() {
            return Err(invalid("Invalid text position"));
        }
        let container = creation
            .container
            .as_deref()
            .map(|id| self.editable_item(id))
            .transpose()?;
        if let Some(container) = container {
            self.validate_new_label(container, creation.position, size)?;
        }
        Ok(container)
    }

    fn validate_new_label(
        &self,
        container: &Item,
        position: [f64; 2],
        size: [f64; 2],
    ) -> Result<(), Error> {
        let values = elements(&self.document)?;
        let value = &values[container.index];
        if value
            .get("boundElements")
            .is_some_and(|bound| !bound.is_null() && !bound.is_array())
        {
            return Err(invalid("Malformed container bindings need source editing"));
        }
        let reverse = value
            .get("boundElements")
            .and_then(Value::as_array)
            .is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| entry.get("type").and_then(Value::as_str) == Some("text"))
            });
        let forward = self.items.iter().any(|text| {
            values[text.index]
                .get("containerId")
                .and_then(Value::as_str)
                == Some(&container.id)
        });
        if reverse || forward {
            return Err(invalid("This object already has a label."));
        }
        self.label_target(container)?;
        if container.is_shape() {
            container.check_label(container.bounds, position, size)?;
        }
        Ok(())
    }
}

impl TextCreation {
    fn element(&self) -> Result<Element, Error> {
        let mut shape = Element::new(
            Kind::Text,
            Profile::V0_18_1,
            self.id.as_str().into(),
            timestamp().into(),
        )?;
        shape.set_text_content(self.content.clone())?;
        for (key, value) in [
            (element::X, self.position[0]),
            (element::Y, self.position[1]),
        ] {
            shape.set(key, Number::from_f64(value)?)?;
        }
        self.font.write(&mut shape, None)?;
        shape.set_raw("autoResize", json!(true));
        if let Some(container) = &self.container {
            shape.set_raw("containerId", json!(container));
        }
        self.style.apply(&mut shape)?;
        Ok(shape)
    }
}

pub(super) fn text_style(value: &Value) -> Result<TextStyle, Error> {
    let font = TextStyle {
        align: TextAlign::from_wire(value["textAlign"].as_str().unwrap_or("left")),
        vertical: VerticalAlign::from_wire(value["verticalAlign"].as_str().unwrap_or("top")),
        family: value
            .get("fontFamily")
            .map_or(Some(1), Value::as_i64)
            .and_then(|family| i32::try_from(family).ok())
            .ok_or_else(|| invalid("Invalid text font family"))?,
        size: value
            .get("fontSize")
            .map_or(Some(20.0), Value::as_f64)
            .ok_or_else(|| invalid("Invalid font size"))?,
        line_height: value
            .get("lineHeight")
            .map_or(Some(1.25), Value::as_f64)
            .ok_or_else(|| invalid("Invalid line height"))?,
    };
    validate_font(&font)?;
    Ok(font)
}
fn validate_font(font: &TextStyle) -> Result<(), Error> {
    if matches!(font.align, TextAlign::Unknown(_))
        || matches!(font.vertical, VerticalAlign::Unknown(_))
    {
        return Err(invalid(
            "Unsupported text alignment. Edit this label in Source.",
        ));
    }
    if ![1, 2, 3, 5, 6, 7, 8, 9].contains(&font.family)
        || !font.size.is_finite()
        || !(1.0..=512.0).contains(&font.size)
        || !font.line_height.is_finite()
        || !(0.5..=4.0).contains(&font.line_height)
    {
        return Err(invalid(
            "Text font or line height exceeds native editing limits",
        ));
    }
    Ok(())
}
fn validate_content(content: &TextContent) -> Result<[f64; 2], Error> {
    wrapping::validate(&content.original, &content.display)?;
    let width = content.width.as_f64().unwrap_or(f64::NAN);
    let height = content.height.as_f64().unwrap_or(f64::NAN);
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || width > 16_384.0
        || height > 16_384.0
    {
        return Err(invalid("Text dimensions exceed the drawing limits."));
    }
    Ok([width, height])
}
