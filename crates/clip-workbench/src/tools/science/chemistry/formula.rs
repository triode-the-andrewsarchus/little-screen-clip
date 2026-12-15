use super::ELEMENTS;
use std::collections::BTreeMap;

type Atoms = BTreeMap<usize, u64>;
struct Reader<'a> {
    rest: &'a str,
}

pub(super) fn parse(text: &str) -> Result<Atoms, String> {
    if text.len() > 4096 {
        return Err("Formula is too long".into());
    }
    let formula: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '₀'..='₉' => char::from(b'0' + (c as u32 - '₀' as u32) as u8),
            '.' | '⋅' => '·',
            c => c,
        })
        .collect();
    let mut atoms = Atoms::new();
    for (i, part) in formula.split('·').enumerate() {
        let mut parser = Reader { rest: part };
        if i == 0 && part.starts_with(|c: char| c.is_ascii_digit()) {
            return Err("Start with an element or group. Isotopes and leading coefficients are unsupported.".into());
        }
        let factor = parser.number()?;
        let group = parser.sequence(0)?;
        if !parser.rest.is_empty() {
            return Err("Unexpected closing bracket".into());
        }
        combine(&mut atoms, group, factor)?;
    }
    Ok(atoms)
}

impl Reader<'_> {
    fn number(&mut self) -> Result<u64, String> {
        let end = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        if end == 0 {
            return Ok(1);
        }
        let (digits, tail) = self.rest.split_at(end);
        self.rest = tail;
        digits
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| "Counts must be positive integers".into())
    }

    fn sequence(&mut self, depth: u8) -> Result<Atoms, String> {
        if depth > 20 {
            return Err("Too many nested groups".into());
        }
        let mut atoms = Atoms::new();
        while let Some(ch) = self.rest.chars().next() {
            let group = match ch {
                ')' | ']' => break,
                '(' | '[' => {
                    self.rest = &self.rest[1..];
                    let group = self.sequence(depth + 1)?;
                    let close = if ch == '(' { ')' } else { ']' };
                    self.rest = self
                        .rest
                        .strip_prefix(close)
                        .ok_or_else(|| format!("Expected {close}"))?;
                    group
                }
                'A'..='Z' => self.element()?,
                _ => {
                    return Err(format!(
                        "Unexpected “{ch}”. Element symbols are case sensitive."
                    ));
                }
            };
            combine(&mut atoms, group, self.number()?)?;
        }
        if atoms.is_empty() {
            return Err("Enter an element or group".into());
        }
        Ok(atoms)
    }

    fn element(&mut self) -> Result<Atoms, String> {
        let len = 1 + usize::from(
            self.rest
                .as_bytes()
                .get(1)
                .is_some_and(u8::is_ascii_lowercase),
        );
        let (symbol, tail) = self.rest.split_at(len);
        self.rest = tail;
        let i = ELEMENTS
            .iter()
            .position(|e| e.symbol == symbol)
            .ok_or_else(|| format!("Unknown element “{symbol}”"))?;
        Ok(BTreeMap::from([(i + 1, 1)]))
    }
}

fn combine(dest: &mut Atoms, source: Atoms, factor: u64) -> Result<(), String> {
    for (z, n) in source {
        let total = dest.entry(z).or_default();
        *total = n
            .checked_mul(factor)
            .and_then(|v| total.checked_add(v))
            .filter(|&n| n <= 1_000_000_000)
            .ok_or_else(|| "Atom count exceeds one billion".to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_unicode_subscripts_complexes_and_hydrates() {
        assert_eq!(
            parse("K₄[Fe(CN)₆]").unwrap(),
            Atoms::from([(19, 4), (26, 1), (6, 6), (7, 6)])
        );
        let ions = parse("CuSO4·5H2O").unwrap();
        assert_eq!(ions, parse("CuSO4.5H2O").unwrap());
        assert_eq!(ions[&8], 9);
        assert_eq!(ions[&1], 10);
        let mass: f64 = ions
            .iter()
            .map(|(&z, &n)| ELEMENTS[z - 1].weight() * n as f64)
            .sum();
        assert!((mass - 249.691).abs() < 1e-6);
    }
    #[test]
    fn rejects_ambiguous_and_invalid_formulas() {
        for s in [
            "",
            "SO4-",
            "H0",
            "K[OH)",
            "()",
            "(H2",
            "H9999999999999999999",
            "Xx",
            "0.3H2O",
            "H²",
            "2H2O",
            "H2O·",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
    }
}

#[test]
fn formula_editor_replaces_period_and_keeps_the_insertion_point() {
    use super::Chemistry;
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder().with_size([1050., 600.]).build_ui_state(
        |ui, state: &mut Chemistry| state.formula(ui),
        Chemistry {
            input: String::new(),
            ..Default::default()
        },
    );
    h.get_by_role(egui::accesskit::Role::TextInput).click();
    h.run();
    for part in ["CuSO4", ".", "5H2O"] {
        h.get_by_role(egui::accesskit::Role::TextInput)
            .type_text(part);
        h.run();
    }
    assert_eq!(h.state().input, "CuSO4·5H2O");
}
