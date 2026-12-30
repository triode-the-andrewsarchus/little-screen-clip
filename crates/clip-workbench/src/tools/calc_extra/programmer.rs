//! Exact integer arithmetic. Primality and factoring are bounded to unsigned 64 bits.
use super::{Cache, Ui, card, choice, copy, field, row};
use crate::tools::view::number_size;
use num_bigint::{BigInt, BigUint, Sign};
use num_traits::{One, Signed, ToPrimitive, Zero};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const PAGES: &[&str] = &["Integers", "Modular arithmetic", "Combinatorics"];

pub(super) struct Programmer {
    pub(super) tab: crate::tools::standalone::Page,
    a: String,
    b: String,
    modulus: String,
    base: u32,
    out_base: u32,
    n: u32,
    k: u32,
    factors: Cache<u64, Vec<u64>>,
    modular: Cache<[BigInt; 3], Vec<(&'static str, String)>>,
    counts: Cache<(u32, u32), Vec<(&'static str, BigUint)>>,
}

impl Default for Programmer {
    fn default() -> Self {
        Self {
            tab: Default::default(),
            a: "65535".into(),
            b: "12".into(),
            modulus: "101".into(),
            base: 10,
            out_base: 36,
            n: 52,
            k: 5,
            factors: Default::default(),
            modular: Default::default(),
            counts: Default::default(),
        }
    }
}

pub(in crate::tools) fn parse(text: &str, radix: u32) -> Result<BigInt, String> {
    let input = text.trim().replace('_', "");
    let negative = input.starts_with('-');
    let input = input.strip_prefix(['+', '-']).unwrap_or(&input);
    let (radix, number) = match input.as_bytes() {
        [b'0', b'x' | b'X', ..] => (16, &input[2..]),
        [b'0', b'b' | b'B', ..] => (2, &input[2..]),
        [b'0', b'o' | b'O', ..] => (8, &input[2..]),
        _ => (radix, input),
    };
    // BigUint accepts a leading plus, but the sign was already consumed.
    if number.starts_with('+') {
        return Err("Use a single sign before the base prefix.".into());
    }
    let value = BigUint::parse_bytes(number.as_bytes(), radix)
        .ok_or_else(|| format!("Enter digits in base {radix}."))?;
    Ok(BigInt::from_biguint(
        if negative { Sign::Minus } else { Sign::Plus },
        value,
    ))
}

fn gcd(mut a: BigUint, mut b: BigUint) -> BigUint {
    while !b.is_zero() {
        (a, b) = (b.clone(), a % b);
    }
    a
}

fn arithmetic(
    [a, b, m]: [BigInt; 3],
    _: &AtomicBool,
) -> Result<Vec<(&'static str, String)>, String> {
    if m <= BigInt::one() {
        return Err("Choose a modulus of at least 2.".into());
    }
    let norm = |n: BigInt| ((n % &m) + &m) % &m;
    let inverse = a.modinv(&m);
    let power = if b.sign() == Sign::Minus {
        inverse.as_ref().map(|inv| inv.modpow(&(-&b), &m))
    } else {
        Some(a.modpow(&b, &m))
    };
    let optional = |n: Option<BigInt>| n.map_or_else(|| "No inverse".into(), |n| n.to_string());
    Ok(vec![
        ("A mod m", norm(a.clone()).to_string()),
        ("B mod m", norm(b.clone()).to_string()),
        ("(A + B) mod m", norm(&a + &b).to_string()),
        ("(A − B) mod m", norm(&a - &b).to_string()),
        ("(A × B) mod m", norm(&a * &b).to_string()),
        ("A⁻¹ mod m", optional(inverse)),
        ("A^B mod m", optional(power)),
    ])
}

fn combinatorics(
    (n, k): (u32, u32),
    cancel: &AtomicBool,
) -> Result<Vec<(&'static str, BigUint)>, String> {
    if k > n {
        return Err("The selection cannot exceed the population.".into());
    }
    let mut factorial = BigUint::one();
    let mut permutation = BigUint::one();
    let mut choose = BigUint::one();
    for i in 1..=n {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        factorial *= i;
        if i <= k {
            permutation *= n + 1 - i;
            choose *= n + 1 - i;
            choose /= i;
        }
    }
    Ok(vec![
        ("Combinations  ·  n choose k", choose),
        ("Permutations  ·  nPk", permutation),
        ("Ordered, with replacement  ·  nᵏ", BigUint::from(n).pow(k)),
        ("Factorial  ·  n!", factorial),
    ])
}

impl Programmer {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        if !self.tab.fixed {
            choice(ui, &mut self.tab.index, PAGES);
            ui.add_space(2.);
        }
        if self.tab.index == 2 {
            self.combinations(ui);
            return;
        }
        ui.columns(2, |cols| {
            card(&mut cols[0], "Operands", |ui| {
                field(ui, "A", &mut self.a);
                field(ui, "B", &mut self.b);
                if self.tab.index == 1 {
                    field(ui, "Modulus m", &mut self.modulus);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Radix");
                    for base in [2, 8, 10, 16] {
                        ui.selectable_value(&mut self.base, base, base.to_string());
                    }
                    ui.add(
                        egui::DragValue::new(&mut self.base)
                            .min_size(number_size(ui, "Base 88"))
                            .prefix("Base ")
                            .range(2..=36),
                    );
                    if ui.button("Swap A / B").clicked() {
                        std::mem::swap(&mut self.a, &mut self.b);
                    }
                });
                ui.weak("Prefixes 0b, 0o and 0x override the input base.");
            });
            let Ok(a) = parse(&self.a, self.base).inspect_err(|e| {
                cols[0].colored_label(cols[0].visuals().error_fg_color, e);
            }) else {
                return;
            };
            if self.tab.index == 0 {
                self.radices(&mut cols[0], &a);
            }
            let Ok(b) = parse(&self.b, self.base).inspect_err(|e| {
                cols[1].colored_label(cols[1].visuals().error_fg_color, e);
            }) else {
                return;
            };
            card(&mut cols[1], "Common factors", |ui| {
                let divisor = gcd(a.magnitude().clone(), b.magnitude().clone());
                if divisor.is_zero() {
                    ui.weak("Both operands are zero.");
                    return;
                }
                row(ui, "GCD", &divisor);
                row(ui, "LCM", a.magnitude() / &divisor * b.magnitude());
                if !b.is_zero() {
                    row(
                        ui,
                        "Reduced A / B",
                        format!(
                            "{} / {}",
                            &a / BigInt::from(divisor.clone()) * b.signum(),
                            b.magnitude() / &divisor
                        ),
                    );
                }
            });
            if self.tab.index == 0 {
                self.primes(&mut cols[1], &a);
            } else {
                match parse(&self.modulus, self.base) {
                    Ok(m) => {
                        if let Some(values) =
                            self.modular.get(&mut cols[1], false, [a, b, m], arithmetic)
                        {
                            card(&mut cols[1], "Residues", |ui| {
                                for (label, value) in values {
                                    row(ui, label, value);
                                }
                            });
                        }
                    }
                    Err(e) => {
                        cols[0].colored_label(cols[0].visuals().error_fg_color, e);
                    }
                }
            }
        });
    }

    fn radices(&mut self, ui: &mut Ui, a: &BigInt) {
        card(ui, "Convert A", |ui| {
            for (label, radix) in [
                ("Binary", 2),
                ("Octal", 8),
                ("Decimal", 10),
                ("Hexadecimal", 16),
            ] {
                row(ui, label, a.to_str_radix(radix).to_ascii_uppercase());
            }
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.out_base)
                        .min_size(number_size(ui, "Base 88"))
                        .prefix("Base ")
                        .range(2..=36),
                );
                copy(ui, &a.to_str_radix(self.out_base).to_ascii_uppercase());
            });
            ui.weak(format!("{} magnitude bits", a.bits()));
        });
    }

    fn primes(&mut self, ui: &mut Ui, a: &BigInt) {
        card(ui, "Prime factors of |A|", |ui| {
            let Some(n) = a.magnitude().to_u64() else {
                ui.weak("Factorization supports magnitudes up to 2⁶⁴ − 1.");
                return;
            };
            if n < 2 {
                ui.weak("No prime factorization.");
                return;
            }
            let Some(factors) = self.factors.get(ui, false, n, factor) else {
                return;
            };
            let mut terms = Vec::new();
            let mut divisors = 1;
            let mut phi = n;
            for group in factors.chunk_by(|a, b| a == b) {
                let p = group[0];
                let count = group.len();
                divisors *= count + 1;
                phi = phi / p * (p - 1);
                terms.push(if count == 1 {
                    p.to_string()
                } else {
                    format!("{p}^{count}")
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(if factors.len() == 1 {
                    "Prime"
                } else {
                    "Composite"
                });
                copy(ui, &terms.join(" × "));
            });
            row(ui, "Divisor count", divisors);
            row(ui, "Euler’s φ", phi);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.weak("Use a factor as B");
                for group in factors.chunk_by(|a, b| a == b) {
                    let value = group[0];
                    if ui
                        .button(value.to_string())
                        .on_hover_text("Set operand B to this factor")
                        .clicked()
                    {
                        self.b = BigUint::from(value)
                            .to_str_radix(self.base)
                            .to_ascii_uppercase();
                    }
                }
            });
        });
    }

    fn combinations(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Population n");
            ui.add(
                egui::DragValue::new(&mut self.n)
                    .min_size(number_size(ui, "8888"))
                    .range(0..=5000),
            );
            self.k = self.k.min(self.n);
            ui.label("Selection k");
            ui.add(
                egui::DragValue::new(&mut self.k)
                    .min_size(number_size(ui, "8888"))
                    .range(0..=self.n),
            );
        });
        let Some(values) = self.counts.get(ui, false, (self.n, self.k), combinatorics) else {
            return;
        };
        if self.n > 0 && self.n <= 100 {
            let (r, response) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), 89.),
                egui::Sense::click_and_drag(),
            );
            let columns = self.n.min(25);
            let rows = self.n.div_ceil(columns);
            let step = egui::vec2(
                (r.width() / columns as f32).min(35.),
                (r.height() / rows as f32).min(35.),
            );
            for i in 0..self.n {
                let center = r.left_top()
                    + step * egui::vec2((i % columns) as f32 + 0.5, (i / columns) as f32 + 0.5);
                let radius = step.x.min(step.y) * 0.33;
                if i < self.k {
                    ui.painter()
                        .circle_filled(center, radius, ui.visuals().hyperlink_color);
                } else {
                    ui.painter().circle_stroke(
                        center,
                        radius,
                        (1.5, ui.visuals().weak_text_color()),
                    );
                }
                if response
                    .interact_pointer_pos()
                    .is_some_and(|p| p.distance(center) < radius * 1.5)
                {
                    self.k = i + 1;
                }
            }
            response.on_hover_text("Drag across the population to set the selection size");
        }
        for pair in values.chunks(2) {
            ui.columns(2, |cols| {
                for (ui, (title, n)) in cols.iter_mut().zip(pair) {
                    card(ui, title, |ui| {
                        let digits = n.to_string();
                        if digits.len() > 110 {
                            ui.weak(format!("{} digits", digits.len()));
                            ui.monospace(format!(
                                "{}…{}",
                                &digits[..45],
                                &digits[digits.len() - 36..]
                            ));
                            if ui.button("Copy all digits").clicked() {
                                ui.ctx().copy_text(digits);
                            }
                        } else {
                            copy(ui, &digits);
                        }
                    });
                }
            });
        }
    }
}

fn mul(a: u64, b: u64, n: u64) -> u64 {
    (u128::from(a) * u128::from(b) % u128::from(n)) as u64
}

fn prime(n: u64) -> bool {
    if n < 2 {
        return false;
    }
    if n.is_multiple_of(2) {
        return n == 2;
    }
    let k = (n - 1).trailing_zeros();
    let d = (n - 1) >> k;
    // Deterministic Miller–Rabin witnesses for n < 2^64.
    [2, 325, 9375, 28178, 450775, 9780504, 1795265022]
        .into_iter()
        .all(|a| {
            if a % n == 0 {
                return true;
            }
            let (mut x, mut p, mut b) = (1, d, a % n);
            while p != 0 {
                if p & 1 == 1 {
                    x = mul(x, b, n);
                }
                p >>= 1;
                b = mul(b, b, n);
            }
            if x == 1 || x == n - 1 {
                return true;
            }
            (1..k).any(|_| {
                x = mul(x, x, n);
                x == n - 1
            })
        })
}

fn divisor(n: u64, cancel: &AtomicBool) -> Result<u64, String> {
    if n.is_multiple_of(2) {
        return Ok(2);
    }
    for seed in 1..=24 {
        let f = |x| ((u128::from(mul(x, x, n)) + seed) % u128::from(n)) as u64;
        let (mut a, mut b) = (2, 2);
        for _ in 0..120_000 {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            a = f(a);
            b = f(f(b));
            let (mut x, mut y) = (a.abs_diff(b), n);
            while y != 0 {
                (x, y) = (y, x % y);
            }
            if x == n {
                break;
            }
            if x > 1 {
                return Ok(x);
            }
        }
    }
    Err("Factor search reached its iteration limit.".into())
}

fn factor(n: u64, cancel: &AtomicBool) -> Result<Vec<u64>, String> {
    let mut factors = Vec::new();
    let mut work = vec![n];
    while let Some(v) = work.pop() {
        if v <= 1 {
            continue;
        }
        if prime(v) {
            factors.push(v);
        } else {
            let d = divisor(v, cancel)?;
            work.extend([d, v / d]);
        }
    }
    factors.sort_unstable();
    Ok(factors)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_width_and_pseudoprime() {
        assert!(prime(18446744073709551557));
        assert!(!prime(341550071728321));
        let f = factor(u64::MAX, &AtomicBool::new(false)).unwrap();
        assert_eq!(f, [3, 5, 17, 257, 641, 65537, 6700417]);
        assert_eq!(
            factor(1000000007 * 1000000009, &AtomicBool::new(false)).unwrap(),
            [1000000007, 1000000009]
        );
    }
    #[test]
    fn signed_bases_modular_power_and_counting() {
        assert_eq!(parse("-0xFF", 2).unwrap(), BigInt::from(-255));
        assert_eq!(parse("+0b11_01", 10).unwrap(), BigInt::from(13));
        for input in ["-+12", "++12", "0x+1", "+0b+1"] {
            assert!(parse(input, 10).is_err(), "{input}");
        }
        let r = arithmetic([3.into(), (-2).into(), 7.into()], &AtomicBool::new(false)).unwrap();
        assert_eq!(r.last().unwrap().1, "4");
        let c = combinatorics((52, 5), &AtomicBool::new(false)).unwrap();
        assert_eq!(c[0].1.to_string(), "2598960");
    }
}
