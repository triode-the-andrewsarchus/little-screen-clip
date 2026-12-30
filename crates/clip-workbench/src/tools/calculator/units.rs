//! Comprehensive offline unit catalog, exact rational dimensional algebra,
//! persisted custom user units, and multi-engine unit stripping/formatting.
//!
//! ## Symbol Collision Policy
//! 1. **User scope precedence:** Bound variables in `Scope.vars` and functions
//!    in `Scope.funcs` always take precedence over single-letter unit symbols
//!    (`m`, `s`, `A`, `V`, `J`, `W`, `N`, `C`, `F`, `H`, `K`, `L`, `S`, `T`).
//! 2. **Algebra protection for lowercase single letters:** Bare `m`, `s`, `g`,
//!    `h`, `l`, `t`, `b` stay algebraic variables in pure equations like
//!    `m^2 + 2*m + 1 = 0`. They resolve as units in explicit `to`/`in`
//!    targets, in spaced number-unit quantities (`10 m`, `50 g`, `2 h`), or
//!    (`m`, `s`) when the expression already contains another unambiguous unit
//!    (`10*J/(196x^2) = 4*kW/s`).
//! 3. **Qalculate Appendix C canonical collisions:**
//!    - `pt`: PostScript point (`1/72 in`); use `pint` or `pt_us` / `pt_imp` for capacity.
//!    - `pc`: parsec; use `pica` / `ata_pica` for typographic pica.
//!    - `rad`: radian (dimensionless angle); use `rad_dose` for absorbed radiation dose.
//!    - `G`: gauss (`10^-4 T`); use `G_0` / physical constant context for gravity.
//!    - `T`: tesla (standalone) vs `T` prefix (`tera-` on another unit, e.g. `TW`, `THz`).
//!    - `B`: byte (standalone) vs `bel` / `dB` for logarithmic ratio (`KiB`, `MB`, `dBW`).

use super::expression::{Expr, Scope, is_variable, number_len};
use super::workers::Answer;
use little_clip_core::{
    config::get_user_config_path,
    file_source::{create_file_in, read_file_snapshot_with_source},
    kernel_interface::create_content_directory,
};
use num_traits::ToPrimitive;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fmt,
    path::Path,
    sync::{LazyLock, RwLock},
};

/// 8-component rational dimension vector: `[L, M, T, I, Θ, N, J, D]`.
/// `D` is information/data in bits; angles (`rad`) are dimensionless.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DimExp(pub [SmallRat; 8]);

impl DimExp {
    pub const DIMENSIONLESS: Self = Self([SmallRat::ZERO; 8]);
    pub const LENGTH: Self = Self::basis(0);
    pub const MASS: Self = Self::basis(1);
    pub const TIME: Self = Self::basis(2);
    pub const CURRENT: Self = Self::basis(3);
    pub const TEMP: Self = Self::basis(4);
    pub const AMOUNT: Self = Self::basis(5);
    pub const LUMINOUS: Self = Self::basis(6);
    pub const DATA: Self = Self::basis(7);

    const fn basis(idx: usize) -> Self {
        let mut arr = [SmallRat::ZERO; 8];
        arr[idx] = SmallRat::ONE;
        Self(arr)
    }

    pub fn area() -> Self {
        Self::LENGTH.scale(SmallRat::from_int(2))
    }

    pub fn volume() -> Self {
        Self::LENGTH.scale(SmallRat::from_int(3))
    }

    pub fn speed() -> Self {
        Self::LENGTH.sub(Self::TIME)
    }

    pub fn force() -> Self {
        Self::MASS
            .add(Self::LENGTH)
            .sub(Self::TIME.scale(SmallRat::from_int(2)))
    }

    pub fn energy() -> Self {
        Self::MASS
            .add(Self::area())
            .sub(Self::TIME.scale(SmallRat::from_int(2)))
    }

    pub fn power() -> Self {
        Self::energy().sub(Self::TIME)
    }

    pub fn pressure() -> Self {
        Self::force().sub(Self::area())
    }

    pub fn frequency() -> Self {
        Self::TIME.scale(SmallRat::from_int(-1))
    }

    pub fn charge() -> Self {
        Self::CURRENT.add(Self::TIME)
    }

    pub fn voltage() -> Self {
        Self::power().sub(Self::CURRENT)
    }

    pub fn capacitance() -> Self {
        Self::charge().sub(Self::voltage())
    }

    pub fn resistance() -> Self {
        Self::voltage().sub(Self::CURRENT)
    }

    pub fn conductance() -> Self {
        Self::CURRENT.sub(Self::voltage())
    }

    pub fn mag_flux() -> Self {
        Self::voltage().add(Self::TIME)
    }

    pub fn mag_flux_density() -> Self {
        Self::mag_flux().sub(Self::area())
    }

    pub fn inductance() -> Self {
        Self::mag_flux().sub(Self::CURRENT)
    }

    pub fn is_dimensionless(self) -> bool {
        self.0.iter().all(|r| r.is_zero())
    }

    // These infallible forms are confined to the fixed catalog definitions.
    // User expressions and custom units propagate checked arithmetic errors.
    fn add(self, rhs: Self) -> Self {
        self.checked_add(rhs).expect("built-in dimensions fit")
    }

    fn sub(self, rhs: Self) -> Self {
        self.checked_sub(rhs).expect("built-in dimensions fit")
    }

    fn scale(self, factor: SmallRat) -> Self {
        self.checked_scale(factor).expect("built-in dimensions fit")
    }

    fn checked_add(mut self, rhs: Self) -> Result<Self, &'static str> {
        for (a, b) in self.0.iter_mut().zip(rhs.0) {
            *a = a.add(b)?;
        }
        Ok(self)
    }

    fn checked_sub(mut self, rhs: Self) -> Result<Self, &'static str> {
        for (a, b) in self.0.iter_mut().zip(rhs.0) {
            *a = a.sub(b)?;
        }
        Ok(self)
    }

    fn checked_scale(mut self, factor: SmallRat) -> Result<Self, &'static str> {
        for a in &mut self.0 {
            *a = a.mul(factor)?;
        }
        Ok(self)
    }

    fn div_rat(self, factor: SmallRat) -> Result<Self, &'static str> {
        self.checked_scale(factor.recip().ok_or(EXPONENT_RANGE)?)
    }

    pub fn display_name(self) -> String {
        if self.is_dimensionless() {
            return "dimensionless".into();
        }
        let named = [
            (Self::LENGTH, "length"),
            (Self::MASS, "mass"),
            (Self::TIME, "time"),
            (Self::CURRENT, "current"),
            (Self::TEMP, "temperature"),
            (Self::AMOUNT, "amount"),
            (Self::LUMINOUS, "luminous intensity"),
            (Self::DATA, "data"),
            (Self::area(), "area"),
            (Self::volume(), "volume"),
            (Self::speed(), "speed"),
            (
                Self::LENGTH.sub(Self::TIME.scale(SmallRat::from_int(2))),
                "acceleration",
            ),
            (Self::force(), "force"),
            (Self::energy(), "energy"),
            (Self::power(), "power"),
            (Self::pressure(), "pressure"),
            (Self::frequency(), "frequency"),
            (Self::charge(), "electric charge"),
            (Self::voltage(), "voltage"),
            (Self::capacitance(), "capacitance"),
            (Self::resistance(), "resistance"),
            (Self::conductance(), "conductance"),
            (Self::mag_flux(), "magnetic flux"),
            (Self::mag_flux_density(), "magnetic flux density"),
            (Self::inductance(), "inductance"),
            (Self::DATA.sub(Self::TIME), "data rate"),
        ];
        for (d, label) in named {
            if d == self {
                return label.into();
            }
        }
        let syms = ["L", "M", "T", "I", "Θ", "N", "J", "D"];
        let parts: Vec<String> = self
            .0
            .iter()
            .zip(syms)
            .filter(|(exp, _)| !exp.is_zero())
            .map(|(exp, sym)| {
                if *exp == SmallRat::ONE {
                    sym.to_owned()
                } else {
                    format!("{sym}^{exp}")
                }
            })
            .collect();
        format!("[{}]", parts.join(" "))
    }
}

impl fmt::Debug for DimExp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

const EXPONENT_RANGE: &str = "Unit exponent or coefficient is out of range.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SmallRat {
    pub num: i16,
    pub den: i16,
}

impl SmallRat {
    pub const ZERO: Self = Self { num: 0, den: 1 };
    pub const ONE: Self = Self { num: 1, den: 1 };

    pub const fn from_int(n: i16) -> Self {
        Self { num: n, den: 1 }
    }

    pub fn from_frac(num: i32, den: i32) -> Option<Self> {
        let reduced = Rat::from_frac(num.into(), den.into())?;
        Some(Self {
            num: reduced.num.try_into().ok()?,
            den: reduced.den.try_into().ok()?,
        })
    }

    pub fn is_zero(self) -> bool {
        self.num == 0
    }

    // Widen before subtracting so even the most negative i16 can cancel.
    fn add(self, rhs: Self) -> Result<Self, &'static str> {
        let num = self.num as i32 * rhs.den as i32 + rhs.num as i32 * self.den as i32;
        Self::from_frac(num, self.den as i32 * rhs.den as i32).ok_or(EXPONENT_RANGE)
    }

    fn sub(self, rhs: Self) -> Result<Self, &'static str> {
        let num = self.num as i32 * rhs.den as i32 - rhs.num as i32 * self.den as i32;
        Self::from_frac(num, self.den as i32 * rhs.den as i32).ok_or(EXPONENT_RANGE)
    }

    fn mul(self, rhs: Self) -> Result<Self, &'static str> {
        let num = self.num as i32 * rhs.num as i32;
        Self::from_frac(num, self.den as i32 * rhs.den as i32).ok_or(EXPONENT_RANGE)
    }

    pub fn recip(self) -> Option<Self> {
        Self::from_frac(self.den as i32, self.num as i32)
    }
}

impl fmt::Display for SmallRat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

const fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    if a == 0 { 1 } else { a }
}

/// Reduced positive/negative rational scalar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rat {
    pub num: i128,
    pub den: i128,
}

impl Rat {
    pub const ZERO: Self = Self { num: 0, den: 1 };
    pub const ONE: Self = Self { num: 1, den: 1 };

    pub fn from_frac(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let (num, den) = if den < 0 {
            (num.checked_neg()?, den.checked_neg()?)
        } else {
            (num, den)
        };
        if num == 0 {
            return Some(Self::ZERO);
        }
        let g = gcd_u128(num.unsigned_abs(), den.unsigned_abs());
        let g = i128::try_from(g).ok()?;
        Some(Self {
            num: num / g,
            den: den / g,
        })
    }

    pub fn mul(self, rhs: Self) -> Option<Self> {
        let g1 = gcd_u128(self.num.unsigned_abs(), rhs.den.unsigned_abs()) as i128;
        let g2 = gcd_u128(rhs.num.unsigned_abs(), self.den.unsigned_abs()) as i128;
        let num = (self.num / g1).checked_mul(rhs.num / g2)?;
        let den = (self.den / g2).checked_mul(rhs.den / g1)?;
        Self::from_frac(num, den)
    }

    pub fn div(self, rhs: Self) -> Option<Self> {
        if rhs.num == 0 {
            return None;
        }
        self.mul(Self::from_frac(rhs.den, rhs.num)?)
    }

    pub fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    pub fn to_expr(self) -> Expr {
        if self.den == 1 {
            return int_expr(self.num);
        }
        Expr("/".into(), vec![int_expr(self.num), int_expr(self.den)])
    }

    pub fn parse_decimal_or_frac(text: &str) -> Option<Self> {
        let s = text.trim();
        if s.is_empty() {
            return None;
        }
        if let Some((a, b)) = s.split_once('/') {
            let num = a
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .parse::<i128>()
                .ok()?;
            let den = b
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .parse::<i128>()
                .ok()?;
            return Self::from_frac(num, den);
        }
        // Workers may return the same decimal as 1e-17, 1.000e-17 or
        // 0.100e-16. Keep every significant digit and scale exactly.
        let (digits, exponent) = super::check::decimal_parts(s)?;
        let significant = digits.trim_end_matches('0');
        if matches!(significant, "" | "-" | "+") {
            return (digits.parse::<i128>().ok()? == 0).then_some(Self::ZERO);
        }
        let zeros = i32::try_from(digits.len() - significant.len()).ok()?;
        let pow10 = exponent.checked_add(zeros)?;
        let coeff = Self::from_frac(significant.parse().ok()?, 1)?;
        Scale {
            coeff,
            ..Scale::pow10(pow10)
        }
        .into_exact_rat()
    }
}

fn int_expr(v: i128) -> Expr {
    if v < 0 {
        Expr(
            "neg".into(),
            vec![Expr(v.unsigned_abs().to_string(), Vec::new())],
        )
    } else {
        Expr(v.to_string(), Vec::new())
    }
}

/// Exact multiplicative conversion factor `(coeff) * 10^pow10 * 2^pow2 * pi^pi_pow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    pub coeff: Rat,
    pub pow10: i32,
    pub pow2: i32,
    pub pi_pow: i32,
}

impl Scale {
    pub const ONE: Self = Self {
        coeff: Rat::ONE,
        pow10: 0,
        pow2: 0,
        pi_pow: 0,
    };

    pub const fn pow10(pow10: i32) -> Self {
        Self {
            coeff: Rat::ONE,
            pow10,
            pow2: 0,
            pi_pow: 0,
        }
    }

    pub const fn pow2(pow2: i32) -> Self {
        Self {
            coeff: Rat::ONE,
            pow10: 0,
            pow2,
            pi_pow: 0,
        }
    }

    pub fn from_frac(num: i128, den: i128) -> Self {
        Self {
            coeff: Rat::from_frac(num, den).expect("unit scale denominator must be nonzero"),
            pow10: 0,
            pow2: 0,
            pi_pow: 0,
        }
    }

    // Pull powers out of the coefficient before another conversion. A
    // custom unit can already have a large exponent when it reaches here.
    fn normalize(mut self) -> Option<Self> {
        if self.coeff.num == 0 {
            return Some(Self {
                coeff: Rat::ZERO,
                ..Self::ONE
            });
        }
        for (power, base) in [(&mut self.pow10, 10), (&mut self.pow2, 2)] {
            while self.coeff.num % base == 0 {
                self.coeff.num /= base;
                *power = power.checked_add(1)?;
            }
            while self.coeff.den % base == 0 {
                self.coeff.den /= base;
                *power = power.checked_sub(1)?;
            }
        }
        Some(self)
    }

    /// Collapse `pow10` and `pow2` into exact `Rat` if fitting cleanly in `i128` (and `pi_pow == 0`).
    pub fn into_exact_rat(self) -> Option<Rat> {
        if self.pi_pow != 0 {
            return None;
        }
        let mut num = self.coeff.num;
        let mut den = self.coeff.den;
        if self.pow10 > 0 {
            num = num.checked_mul(10i128.checked_pow(self.pow10 as u32)?)?;
        } else if self.pow10 < 0 {
            den = den.checked_mul(10i128.checked_pow(self.pow10.unsigned_abs())?)?;
        }
        if self.pow2 > 0 {
            num = num.checked_mul(2i128.checked_pow(self.pow2 as u32)?)?;
        } else if self.pow2 < 0 {
            den = den.checked_mul(2i128.checked_pow(self.pow2.unsigned_abs())?)?;
        }
        Rat::from_frac(num, den)
    }

    pub fn mul(self, rhs: Self) -> Option<Self> {
        Self {
            coeff: self.coeff.mul(rhs.coeff)?,
            pow10: self.pow10.checked_add(rhs.pow10)?,
            pow2: self.pow2.checked_add(rhs.pow2)?,
            pi_pow: self.pi_pow.checked_add(rhs.pi_pow)?,
        }
        .normalize()
    }

    pub fn div(self, rhs: Self) -> Option<Self> {
        Self {
            coeff: self.coeff.div(rhs.coeff)?,
            pow10: self.pow10.checked_sub(rhs.pow10)?,
            pow2: self.pow2.checked_sub(rhs.pow2)?,
            pi_pow: self.pi_pow.checked_sub(rhs.pi_pow)?,
        }
        .normalize()
    }

    pub fn pow_int(self, exp: i32) -> Option<Self> {
        if exp == 0 {
            return Some(Self::ONE);
        }
        let abs = exp.unsigned_abs();
        let (base_n, base_d) = if exp > 0 {
            (self.coeff.num, self.coeff.den)
        } else {
            if self.coeff.num == 0 {
                return None;
            }
            (self.coeff.den, self.coeff.num)
        };
        let num = base_n.checked_pow(abs)?;
        let den = base_d.checked_pow(abs)?;
        Self {
            coeff: Rat::from_frac(num, den)?,
            pow10: self.pow10.checked_mul(exp)?,
            pow2: self.pow2.checked_mul(exp)?,
            pi_pow: self.pi_pow.checked_mul(exp)?,
        }
        .normalize()
    }

    pub fn is_one(self) -> bool {
        self.into_exact_rat() == Some(Rat::ONE)
    }

    pub fn to_f64(self) -> f64 {
        self.coeff.to_f64()
            * 10f64.powi(self.pow10)
            * 2f64.powi(self.pow2)
            * std::f64::consts::PI.powi(self.pi_pow)
    }

    pub fn to_expr(self) -> Expr {
        if let Some(rat) = self.into_exact_rat() {
            return rat.to_expr();
        }
        let mut factors_num: Vec<Expr> = Vec::new();
        let mut factors_den: Vec<Expr> = Vec::new();
        if self.coeff.num != 1 {
            factors_num.push(int_expr(self.coeff.num));
        }
        if self.coeff.den != 1 {
            factors_den.push(int_expr(self.coeff.den));
        }
        let mut push_pow = |base: &str, exp: i32| {
            if exp > 0 {
                factors_num.push(if exp == 1 {
                    Expr(base.into(), Vec::new())
                } else {
                    Expr(
                        "^".into(),
                        vec![
                            Expr(base.into(), Vec::new()),
                            Expr(exp.to_string(), Vec::new()),
                        ],
                    )
                });
            } else if exp < 0 {
                let p = exp.unsigned_abs();
                factors_den.push(if p == 1 {
                    Expr(base.into(), Vec::new())
                } else {
                    Expr(
                        "^".into(),
                        vec![
                            Expr(base.into(), Vec::new()),
                            Expr(p.to_string(), Vec::new()),
                        ],
                    )
                });
            }
        };
        push_pow("10", self.pow10);
        push_pow("2", self.pow2);
        push_pow("pi", self.pi_pow);

        let num_expr = product_expr(factors_num).unwrap_or_else(|| Expr("1".into(), Vec::new()));
        match product_expr(factors_den) {
            Some(den_expr) => Expr("/".into(), vec![num_expr, den_expr]),
            None => num_expr,
        }
    }
}

fn product_expr(items: Vec<Expr>) -> Option<Expr> {
    items
        .into_iter()
        .reduce(|acc, item| Expr("*".into(), vec![acc, item]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Linear,
    Affine { offset_si: Scale },
    Logarithmic { ref_si: Scale, factor: i32 },
    RelativeDb,
    Reciprocal,
}

#[derive(Clone, Debug)]
pub struct UnitDef {
    pub symbol: String,
    pub full_name: String,
    pub dim: DimExp,
    pub scale: Scale,
    pub kind: UnitKind,
    pub allow_si_prefix: bool,
    pub allow_iec_prefix: bool,
    /// Single-letter lowercase units stay algebraic unless unit context or explicit target applies.
    pub context_only: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomUnitDef {
    pub symbol: String,
    pub name: String,
    pub definition: String,
    #[serde(default)]
    pub allow_si_prefix: bool,
    #[serde(default)]
    pub allow_iec_prefix: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CustomUnitStore {
    #[serde(default)]
    pub units: Vec<CustomUnitDef>,
}

impl CustomUnitStore {
    // Keep the original order. Later formulas may depend on the unit being edited.
    pub fn upsert(&mut self, def: CustomUnitDef) -> Result<(), String> {
        let index = self
            .units
            .iter()
            .position(|u| u.symbol.trim() == def.symbol)
            .unwrap_or(self.units.len());
        let (previous, _) = custom_catalog(&self.units[..index]);
        def.resolve(&previous)?;
        if let Some(old) = self.units.get_mut(index) {
            *old = def;
        } else {
            self.units.push(def);
        }
        Ok(())
    }

    pub fn file_path() -> Option<std::path::PathBuf> {
        get_user_config_path().map(|p| p.with_file_name("calculator-units.json"))
    }

    pub fn load_from_path(
        path: &Path,
    ) -> Result<(Option<little_clip_core::file_source::FileSource>, Self), String> {
        match read_file_snapshot_with_source(path, 512 * 1024) {
            Ok((bytes, src)) => serde_json::from_slice(&bytes)
                .map(|store| (Some(src), store))
                .map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((None, Self::default())),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save_to_path(
        path: &Path,
        source: Option<little_clip_core::file_source::FileSource>,
        store: &Self,
    ) -> Result<little_clip_core::file_source::FileSource, String> {
        let bytes = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
        if bytes.len() > 512 * 1024 {
            return Err("Custom units file exceeds 512 KiB".into());
        }
        if let Some(file) = source {
            return file.write(path, &bytes);
        }
        let dir = path
            .parent()
            .ok_or("Missing parent directory for custom units")?;
        let dir_handle = create_content_directory(dir).map_err(|e| e.to_string())?;
        little_clip_core::file_source::FileSource::capture_file(&create_file_in(
            path,
            &bytes,
            &dir_handle,
        )?)
    }
}

static UNIT_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn unit_version() -> u64 {
    UNIT_VERSION.load(std::sync::atomic::Ordering::Relaxed)
}

impl CustomUnitDef {
    fn resolve(&self, previous: &HashMap<String, UnitDef>) -> Result<UnitDef, String> {
        let symbol = self.symbol.trim();
        if let Some(warning) = builtin_conflict(symbol) {
            return Err(warning);
        }
        if symbol.is_empty() || !symbol.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Err(format!("Invalid custom unit symbol '{symbol}'."));
        }
        let qty = parse_unit_formula(&self.definition, previous)
            .map_err(|message| format!("Invalid definition for '{symbol}' · {message}"))?;
        Ok(UnitDef {
            symbol: symbol.to_owned(),
            full_name: self.name.clone(),
            dim: qty.dim,
            scale: qty.scale,
            kind: UnitKind::Linear,
            allow_si_prefix: self.allow_si_prefix,
            allow_iec_prefix: self.allow_iec_prefix,
            context_only: false,
        })
    }
}

fn custom_catalog(defs: &[CustomUnitDef]) -> (HashMap<String, UnitDef>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut map = HashMap::new();
    for def in defs {
        match def.resolve(&map) {
            Ok(unit) => {
                map.insert(unit.symbol.clone(), unit);
            }
            Err(message) => warnings.push(message),
        }
    }
    (map, warnings)
}

// Retain ignored definitions in the persisted store so they can be reviewed
// and removed. Only valid, non-conflicting units enter the active catalog.
pub fn set_custom_units(defs: &[CustomUnitDef]) -> Vec<String> {
    let (map, warnings) = custom_catalog(defs);
    if let Ok(mut guard) = CUSTOM_UNITS.write() {
        *guard = map;
        UNIT_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    warnings
}

static CUSTOM_UNITS: LazyLock<RwLock<HashMap<String, UnitDef>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

pub fn builtin_conflict(symbol: &str) -> Option<String> {
    let symbol = symbol.trim();
    lookup_in_table(symbol, &BUILTIN_UNITS.by_symbol, true)
        .map(|_| format!("Custom unit '{symbol}' is disabled because this symbol is built in."))
}

const SI_PREFIXES: &[(&str, &str, i32)] = &[
    ("da", "deca", 1),
    ("q", "quecto", -30),
    ("r", "ronto", -27),
    ("y", "yocto", -24),
    ("z", "zepto", -21),
    ("a", "atto", -18),
    ("f", "femto", -15),
    ("p", "pico", -12),
    ("n", "nano", -9),
    ("u", "micro", -6),
    ("µ", "micro", -6),
    ("μ", "micro", -6),
    ("m", "milli", -3),
    ("c", "centi", -2),
    ("d", "deci", -1),
    ("h", "hecto", 2),
    ("k", "kilo", 3),
    ("M", "mega", 6),
    ("G", "giga", 9),
    ("T", "tera", 12),
    ("P", "peta", 15),
    ("E", "exa", 18),
    ("Z", "zetta", 21),
    ("Y", "yotta", 24),
    ("R", "ronna", 27),
    ("Q", "quetta", 30),
];

const IEC_PREFIXES: &[(&str, &str, i32)] = &[
    ("Ki", "kibi", 10),
    ("Mi", "mebi", 20),
    ("Gi", "gibi", 30),
    ("Ti", "tebi", 40),
    ("Pi", "pebi", 50),
    ("Ei", "exbi", 60),
    ("Zi", "zebi", 70),
    ("Yi", "yobi", 80),
];

struct BuiltinCatalog {
    by_symbol: HashMap<String, UnitDef>,
}

static BUILTIN_UNITS: LazyLock<BuiltinCatalog> = LazyLock::new(build_catalog);

fn insert_aliases(map: &mut HashMap<String, UnitDef>, def: UnitDef, aliases: &[&str]) {
    map.insert(def.symbol.clone(), def.clone());
    for &alias in aliases {
        let mut alt = def.clone();
        alt.symbol = alias.to_owned();
        if alias.len() == 1 && alias.as_bytes()[0].is_ascii_lowercase() {
            alt.context_only = true;
        }
        map.insert(alias.to_owned(), alt);
    }
}

fn linear_def(
    symbol: &str,
    full_name: &str,
    dim: DimExp,
    scale: Scale,
    allow_si_prefix: bool,
    allow_iec_prefix: bool,
) -> UnitDef {
    let context_only = symbol.len() == 1 && symbol.as_bytes()[0].is_ascii_lowercase();
    UnitDef {
        symbol: symbol.to_owned(),
        full_name: full_name.to_owned(),
        dim,
        scale,
        kind: UnitKind::Linear,
        allow_si_prefix,
        allow_iec_prefix,
        context_only,
    }
}

fn build_catalog() -> BuiltinCatalog {
    let mut map = HashMap::new();
    let area = DimExp::area();
    let vol = DimExp::volume();
    let speed = DimExp::speed();
    let force = DimExp::force();
    let energy = DimExp::energy();
    let power = DimExp::power();
    let press = DimExp::pressure();
    let freq = DimExp::frequency();
    let charge = DimExp::charge();
    let volt = DimExp::voltage();
    let cap = DimExp::capacitance();
    let res = DimExp::resistance();
    let cond = DimExp::conductance();
    let flux = DimExp::mag_flux();
    let bfield = DimExp::mag_flux_density();
    let ind = DimExp::inductance();
    let act = freq;
    let dose = DimExp::energy().sub(DimExp::MASS);
    let dyn_visc = press.add(DimExp::TIME);
    let kin_visc = area.sub(DimExp::TIME);

    // 1. SI base & derived units
    insert_aliases(
        &mut map,
        linear_def("m", "meter", DimExp::LENGTH, Scale::ONE, true, false),
        &["meter", "meters", "metre", "metres"],
    );
    insert_aliases(
        &mut map,
        linear_def("g", "gram", DimExp::MASS, Scale::pow10(-3), true, false),
        &["gram", "grams"],
    );
    insert_aliases(
        &mut map,
        linear_def("s", "second", DimExp::TIME, Scale::ONE, true, false),
        &["sec", "second", "seconds"],
    );
    insert_aliases(
        &mut map,
        linear_def("A", "ampere", DimExp::CURRENT, Scale::ONE, true, false),
        &["amp", "amps", "ampere", "amperes"],
    );
    insert_aliases(
        &mut map,
        linear_def("K", "kelvin", DimExp::TEMP, Scale::ONE, true, false),
        &["kelvin", "kelvins"],
    );
    insert_aliases(
        &mut map,
        linear_def("mol", "mole", DimExp::AMOUNT, Scale::ONE, true, false),
        &["mole", "moles"],
    );
    insert_aliases(
        &mut map,
        linear_def("cd", "candela", DimExp::LUMINOUS, Scale::ONE, true, false),
        &["candela"],
    );

    insert_aliases(
        &mut map,
        linear_def("J", "joule", energy, Scale::ONE, true, false),
        &["joule", "joules"],
    );
    insert_aliases(
        &mut map,
        linear_def("W", "watt", power, Scale::ONE, true, false),
        &["watt", "watts"],
    );
    insert_aliases(
        &mut map,
        linear_def("N", "newton", force, Scale::ONE, true, false),
        &["newton", "newtons"],
    );
    insert_aliases(
        &mut map,
        linear_def("Pa", "pascal", press, Scale::ONE, true, false),
        &["pascal", "pascals"],
    );
    insert_aliases(
        &mut map,
        linear_def("Hz", "hertz", freq, Scale::ONE, true, false),
        &["hertz"],
    );
    insert_aliases(
        &mut map,
        linear_def("C", "coulomb", charge, Scale::ONE, true, false),
        &["coulomb", "coulombs"],
    );
    insert_aliases(
        &mut map,
        linear_def("V", "volt", volt, Scale::ONE, true, false),
        &["volt", "volts"],
    );
    insert_aliases(
        &mut map,
        linear_def("F", "farad", cap, Scale::ONE, true, false),
        &["farad", "farads"],
    );
    insert_aliases(
        &mut map,
        linear_def("ohm", "ohm", res, Scale::ONE, true, false),
        &["Ω", "Ohm", "ohms"],
    );
    insert_aliases(
        &mut map,
        linear_def("S", "siemens", cond, Scale::ONE, true, false),
        &["siemens"],
    );
    insert_aliases(
        &mut map,
        linear_def("Wb", "weber", flux, Scale::ONE, true, false),
        &["weber", "webers"],
    );
    insert_aliases(
        &mut map,
        linear_def("T", "tesla", bfield, Scale::ONE, true, false),
        &["tesla", "teslas"],
    );
    insert_aliases(
        &mut map,
        linear_def("H", "henry", ind, Scale::ONE, true, false),
        &["henry", "henries"],
    );
    insert_aliases(
        &mut map,
        linear_def("lm", "lumen", DimExp::LUMINOUS, Scale::ONE, true, false),
        &["lumen", "lumens"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "lx",
            "lux",
            DimExp::LUMINOUS.sub(area),
            Scale::ONE,
            true,
            false,
        ),
        &["lux"],
    );
    insert_aliases(
        &mut map,
        linear_def("Bq", "becquerel", act, Scale::ONE, true, false),
        &["becquerel"],
    );
    insert_aliases(
        &mut map,
        linear_def("Gy", "gray", dose, Scale::ONE, true, false),
        &["gray"],
    );
    insert_aliases(
        &mut map,
        linear_def("Sv", "sievert", dose, Scale::ONE, true, false),
        &["sievert"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "kat",
            "katal",
            DimExp::AMOUNT.sub(DimExp::TIME),
            Scale::ONE,
            true,
            false,
        ),
        &["katal"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "rad",
            "radian",
            DimExp::DIMENSIONLESS,
            Scale::ONE,
            true,
            false,
        ),
        &["radian", "radians"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "sr",
            "steradian",
            DimExp::DIMENSIONLESS,
            Scale::ONE,
            true,
            false,
        ),
        &["steradian"],
    );
    insert_aliases(
        &mut map,
        linear_def("L", "liter", vol, Scale::pow10(-3), true, false),
        &["l", "liter", "liters", "litre", "litres"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "cc",
            "cubic centimeter",
            vol,
            Scale::pow10(-6),
            false,
            false,
        ),
        &["cm3"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "tonne",
            "metric ton",
            DimExp::MASS,
            Scale::pow10(3),
            true,
            false,
        ),
        &["metric_ton", "t"],
    );

    // 2. Time & speed
    insert_aliases(
        &mut map,
        linear_def(
            "min",
            "minute",
            DimExp::TIME,
            Scale::from_frac(60, 1),
            false,
            false,
        ),
        &["minute", "minutes"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "h",
            "hour",
            DimExp::TIME,
            Scale::from_frac(3600, 1),
            false,
            false,
        ),
        &["hr", "hour", "hours"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "day",
            "day",
            DimExp::TIME,
            Scale::from_frac(86400, 1),
            false,
            false,
        ),
        &["days", "d"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "wk",
            "week",
            DimExp::TIME,
            Scale::from_frac(604800, 1),
            false,
            false,
        ),
        &["week", "weeks"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "month",
            "month",
            DimExp::TIME,
            Scale::from_frac(2629746, 1),
            false,
            false,
        ),
        &["months"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "yr",
            "year",
            DimExp::TIME,
            Scale::from_frac(31557600, 1),
            false,
            false,
        ),
        &["year", "years"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "century",
            "century",
            DimExp::TIME,
            Scale::from_frac(3155760000, 1),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "mph",
            "mile per hour",
            speed,
            Scale::from_frac(1609344, 3600000),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "kph",
            "kilometer per hour",
            speed,
            Scale::from_frac(1000, 3600),
            false,
            false,
        ),
        &[],
    );

    // 3. Linear imperial, nautical, surveying & archaic
    let inch = Scale::from_frac(254, 10000);
    let foot = Scale::from_frac(3048, 10000);
    let mile = Scale::from_frac(1609344, 1000);
    insert_aliases(
        &mut map,
        linear_def("in", "inch", DimExp::LENGTH, inch, false, false),
        &["inch", "inches"],
    );
    insert_aliases(
        &mut map,
        linear_def("ft", "foot", DimExp::LENGTH, foot, false, false),
        &["foot", "feet"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "yd",
            "yard",
            DimExp::LENGTH,
            Scale::from_frac(9144, 10000),
            false,
            false,
        ),
        &["yard", "yards"],
    );
    insert_aliases(
        &mut map,
        linear_def("mi", "mile", DimExp::LENGTH, mile, false, false),
        &["mile", "miles"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "mil",
            "mil",
            DimExp::LENGTH,
            Scale::from_frac(254, 10_000_000),
            false,
            false,
        ),
        &["thou"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "nmi",
            "nautical mile",
            DimExp::LENGTH,
            Scale::from_frac(1852, 1),
            false,
            false,
        ),
        &["NM"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "kn",
            "knot",
            speed,
            Scale::from_frac(1852, 3600),
            false,
            false,
        ),
        &["kt", "knot", "knots"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "fathom",
            "fathom",
            DimExp::LENGTH,
            foot.mul(Scale::from_frac(6, 1)).unwrap(),
            false,
            false,
        ),
        &["fathoms"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "cable",
            "cable",
            DimExp::LENGTH,
            foot.mul(Scale::from_frac(720, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "league",
            "league",
            DimExp::LENGTH,
            mile.mul(Scale::from_frac(3, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "furlong",
            "furlong",
            DimExp::LENGTH,
            foot.mul(Scale::from_frac(660, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "chain",
            "chain",
            DimExp::LENGTH,
            foot.mul(Scale::from_frac(66, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "rod",
            "rod",
            DimExp::LENGTH,
            foot.mul(Scale::from_frac(33, 2)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "Å",
            "angstrom",
            DimExp::LENGTH,
            Scale::pow10(-10),
            false,
            false,
        ),
        &["angstrom", "angstroms"],
    );
    insert_aliases(
        &mut map,
        linear_def("barn", "barn", area, Scale::pow10(-28), true, false),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def("ha", "hectare", area, Scale::pow10(4), false, false),
        &["hectare", "hectares"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "acre",
            "acre",
            area,
            Scale::from_frac(40468564224, 10_000_000),
            false,
            false,
        ),
        &["acres"],
    );

    // 4. Typography
    insert_aliases(
        &mut map,
        linear_def(
            "pt",
            "point",
            DimExp::LENGTH,
            Scale::from_frac(127, 360_000),
            false,
            false,
        ),
        &["point", "points"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "tex_pt",
            "TeX point",
            DimExp::LENGTH,
            Scale::from_frac(127, 361_350),
            false,
            false,
        ),
        &[],
    );
    let didot = Scale::from_frac(37_597_151, 100_000_000_000);
    insert_aliases(
        &mut map,
        linear_def("dd", "didot", DimExp::LENGTH, didot, false, false),
        &["didot"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "NewDidot",
            "new didot",
            DimExp::LENGTH,
            Scale::from_frac(375, 1_000_000),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "pica",
            "pica",
            DimExp::LENGTH,
            Scale::from_frac(127, 30_000),
            false,
            false,
        ),
        &["ata_pica", "picas"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "cicero",
            "cicero",
            DimExp::LENGTH,
            didot.mul(Scale::from_frac(12, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "twip",
            "twip",
            DimExp::LENGTH,
            Scale::from_frac(127, 7_200_000),
            false,
            false,
        ),
        &["twips"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "px",
            "pixel",
            DimExp::LENGTH,
            Scale::from_frac(127, 480_000),
            false,
            false,
        ),
        &["pixel", "pixels"],
    );

    // 5. Astronomy
    insert_aliases(
        &mut map,
        linear_def(
            "au",
            "astronomical unit",
            DimExp::LENGTH,
            Scale::from_frac(149_597_870_700, 1),
            false,
            false,
        ),
        &["AU"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "ly",
            "light-year",
            DimExp::LENGTH,
            Scale::from_frac(9_460_730_472_580_800, 1),
            true,
            false,
        ),
        &["lightyear"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "pc",
            "parsec",
            DimExp::LENGTH,
            Scale {
                coeff: Rat::from_frac(149_597_870_700 * 648_000, 1).unwrap(),
                pow10: 0,
                pow2: 0,
                pi_pow: -1,
            },
            true,
            false,
        ),
        &["parsec", "parsecs"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "M_sun",
            "solar mass",
            DimExp::MASS,
            Scale {
                coeff: Rat::from_frac(198_847, 100_000).unwrap(),
                pow10: 30,
                pow2: 0,
                pi_pow: 0,
            },
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "R_sun",
            "solar radius",
            DimExp::LENGTH,
            Scale::from_frac(695_700_000, 1),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "M_earth",
            "earth mass",
            DimExp::MASS,
            Scale {
                coeff: Rat::from_frac(59_722, 10_000).unwrap(),
                pow10: 24,
                pow2: 0,
                pi_pow: 0,
            },
            false,
            false,
        ),
        &[],
    );

    // 6. Cooking & capacity
    let gal_us = Scale::from_frac(3_785_411_784, 1_000_000_000_000);
    let gal_imp = Scale::from_frac(454_609, 100_000_000);
    insert_aliases(
        &mut map,
        linear_def("gal", "gallon", vol, gal_us, false, false),
        &["gal_us", "gallon", "gallons"],
    );
    insert_aliases(
        &mut map,
        linear_def("gal_imp", "imperial gallon", vol, gal_imp, false, false),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "qt",
            "quart",
            vol,
            gal_us.div(Scale::from_frac(4, 1)).unwrap(),
            false,
            false,
        ),
        &["quart", "quarts"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "pint",
            "pint",
            vol,
            gal_us.div(Scale::from_frac(8, 1)).unwrap(),
            false,
            false,
        ),
        &["pt_us", "pints"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "pt_imp",
            "imperial pint",
            vol,
            gal_imp.div(Scale::from_frac(8, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "cup",
            "cup",
            vol,
            gal_us.div(Scale::from_frac(16, 1)).unwrap(),
            false,
            false,
        ),
        &["cups"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "cup_metric",
            "metric cup",
            vol,
            Scale::from_frac(25, 100_000),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "floz",
            "fluid ounce",
            vol,
            gal_us.div(Scale::from_frac(128, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "tbsp",
            "tablespoon",
            vol,
            gal_us.div(Scale::from_frac(256, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "tsp",
            "teaspoon",
            vol,
            gal_us.div(Scale::from_frac(768, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "gill",
            "gill",
            vol,
            gal_us.div(Scale::from_frac(32, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "bbl",
            "barrel",
            vol,
            gal_us.mul(Scale::from_frac(42, 1)).unwrap(),
            false,
            false,
        ),
        &["barrel"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "peck",
            "peck",
            vol,
            Scale::from_frac(880_976_754_172, 100_000_000_000_000),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "bushel",
            "bushel",
            vol,
            Scale::from_frac(3_523_907_016_688, 100_000_000_000_000),
            false,
            false,
        ),
        &[],
    );

    // 7. Mass, force, pressure, energy, power, viscosity
    let lb = Scale::from_frac(45_359_237, 100_000_000);
    let g_0 = Scale::from_frac(980_665, 100_000);
    let lbf = lb.mul(g_0).unwrap();
    insert_aliases(
        &mut map,
        linear_def(
            "Da",
            "dalton",
            DimExp::MASS,
            Scale {
                coeff: Rat::from_frac(16_605_390_666, 10_000_000_000).unwrap(),
                pow10: -27,
                pow2: 0,
                pi_pow: 0,
            },
            true,
            false,
        ),
        &["u", "amu"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "ct",
            "carat",
            DimExp::MASS,
            Scale::from_frac(2, 10_000),
            false,
            false,
        ),
        &["carat"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "gr",
            "grain",
            DimExp::MASS,
            Scale::from_frac(6_479_891, 100_000_000_000),
            false,
            false,
        ),
        &["grain"],
    );
    insert_aliases(
        &mut map,
        linear_def("lb", "pound", DimExp::MASS, lb, false, false),
        &["lbm", "lbs", "pound", "pounds"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "oz",
            "ounce",
            DimExp::MASS,
            lb.div(Scale::from_frac(16, 1)).unwrap(),
            false,
            false,
        ),
        &["ounce", "ounces"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "ozt",
            "troy ounce",
            DimExp::MASS,
            Scale::from_frac(311_034_768, 10_000_000_000),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "stone",
            "stone",
            DimExp::MASS,
            lb.mul(Scale::from_frac(14, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "slug",
            "slug",
            DimExp::MASS,
            lbf.div(foot).unwrap(),
            false,
            false,
        ),
        &["slugs"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "ton",
            "short ton",
            DimExp::MASS,
            lb.mul(Scale::from_frac(2000, 1)).unwrap(),
            false,
            false,
        ),
        &["ton_us"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "ton_imp",
            "long ton",
            DimExp::MASS,
            lb.mul(Scale::from_frac(2240, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );

    insert_aliases(
        &mut map,
        linear_def("lbf", "pound-force", force, lbf, false, false),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def("kgf", "kilogram-force", force, g_0, false, false),
        &["kp"],
    );
    insert_aliases(
        &mut map,
        linear_def("dyn", "dyne", force, Scale::pow10(-5), true, false),
        &["dyne"],
    );

    insert_aliases(
        &mut map,
        linear_def("bar", "bar", press, Scale::pow10(5), true, false),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "atm",
            "atmosphere",
            press,
            Scale::from_frac(101_325, 1),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "torr",
            "torr",
            press,
            Scale::from_frac(101_325, 760),
            true,
            false,
        ),
        &["mmHg"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "inHg",
            "inch of mercury",
            press,
            Scale::from_frac(338_638_864, 100_000),
            false,
            false,
        ),
        &[],
    );
    let psi = lbf.div(inch.pow_int(2).unwrap()).unwrap();
    insert_aliases(
        &mut map,
        linear_def("psi", "pound per square inch", press, psi, false, false),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "ksi",
            "kilopound per square inch",
            press,
            psi.mul(Scale::pow10(3)).unwrap(),
            false,
            false,
        ),
        &[],
    );

    insert_aliases(
        &mut map,
        linear_def(
            "eV",
            "electronvolt",
            energy,
            Scale {
                coeff: Rat::from_frac(1_602_176_634, 1_000_000_000).unwrap(),
                pow10: -19,
                pow2: 0,
                pi_pow: 0,
            },
            true,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "Wh",
            "watt-hour",
            energy,
            Scale::from_frac(3600, 1),
            true,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "cal",
            "calorie",
            energy,
            Scale::from_frac(4184, 1000),
            true,
            false,
        ),
        &["calorie"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "BTU",
            "British thermal unit",
            energy,
            Scale::from_frac(105_505_585_262, 100_000_000),
            false,
            false,
        ),
        &["btu"],
    );
    insert_aliases(
        &mut map,
        linear_def("erg", "erg", energy, Scale::pow10(-7), true, false),
        &["ergs"],
    );
    let hp_mech = lbf
        .mul(foot)
        .unwrap()
        .mul(Scale::from_frac(550, 1))
        .unwrap();
    insert_aliases(
        &mut map,
        linear_def("hp", "horsepower", power, hp_mech, false, false),
        &["hp_mech"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "hp_metric",
            "metric horsepower",
            power,
            g_0.mul(Scale::from_frac(75, 1)).unwrap(),
            false,
            false,
        ),
        &["PS"],
    );
    insert_aliases(
        &mut map,
        linear_def("P", "poise", dyn_visc, Scale::pow10(-1), true, false),
        &["poise"],
    );
    insert_aliases(
        &mut map,
        linear_def("St", "stokes", kin_visc, Scale::pow10(-4), true, false),
        &["stokes"],
    );

    // 8. Electricity, CGS magnetism, photometry, radiation, data, angles, ratios
    insert_aliases(
        &mut map,
        linear_def(
            "Ah",
            "ampere-hour",
            charge,
            Scale::from_frac(3600, 1),
            true,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def("G", "gauss", bfield, Scale::pow10(-4), true, false),
        &["gauss"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "Oe",
            "oersted",
            DimExp::CURRENT.sub(DimExp::LENGTH),
            Scale {
                coeff: Rat::from_frac(250, 1).unwrap(),
                pow10: 0,
                pow2: 0,
                pi_pow: -1,
            },
            false,
            false,
        ),
        &["oersted"],
    );
    insert_aliases(
        &mut map,
        linear_def("Mx", "maxwell", flux, Scale::pow10(-8), false, false),
        &["maxwell"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "nit",
            "nit",
            DimExp::LUMINOUS.sub(area),
            Scale::ONE,
            false,
            false,
        ),
        &["nits"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "fc",
            "footcandle",
            DimExp::LUMINOUS.sub(area),
            Scale::ONE.div(foot.pow_int(2).unwrap()).unwrap(),
            false,
            false,
        ),
        &["footcandle"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "diopter",
            "diopter",
            DimExp::LENGTH.scale(SmallRat::from_int(-1)),
            Scale::ONE,
            false,
            false,
        ),
        &["dpt"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "Ci",
            "curie",
            act,
            Scale::from_frac(37_000_000_000, 1),
            true,
            false,
        ),
        &["curie"],
    );
    insert_aliases(
        &mut map,
        linear_def("rem", "rem", dose, Scale::pow10(-2), false, false),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "rad_dose",
            "rad (dose)",
            dose,
            Scale::pow10(-2),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "R",
            "roentgen",
            charge.sub(DimExp::MASS),
            Scale::from_frac(258, 1_000_000),
            false,
            false,
        ),
        &["roentgen"],
    );

    insert_aliases(
        &mut map,
        linear_def("bit", "bit", DimExp::DATA, Scale::ONE, true, true),
        &["bits", "b"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "B",
            "byte",
            DimExp::DATA,
            Scale::from_frac(8, 1),
            true,
            true,
        ),
        &["byte", "bytes"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "bps",
            "bit per second",
            DimExp::DATA.sub(DimExp::TIME),
            Scale::ONE,
            true,
            true,
        ),
        &[],
    );

    insert_aliases(
        &mut map,
        linear_def(
            "percent",
            "percent",
            DimExp::DIMENSIONLESS,
            Scale::pow10(-2),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "permille",
            "permille",
            DimExp::DIMENSIONLESS,
            Scale::pow10(-3),
            false,
            false,
        ),
        &["‰"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "ppm",
            "part per million",
            DimExp::DIMENSIONLESS,
            Scale::pow10(-6),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "ppb",
            "part per billion",
            DimExp::DIMENSIONLESS,
            Scale::pow10(-9),
            false,
            false,
        ),
        &[],
    );

    let pi_1 = Scale {
        coeff: Rat::from_frac(1, 180).unwrap(),
        pow10: 0,
        pow2: 0,
        pi_pow: 1,
    };
    insert_aliases(
        &mut map,
        linear_def("deg", "degree", DimExp::DIMENSIONLESS, pi_1, false, false),
        &["degree", "degrees"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "arcmin",
            "arcminute",
            DimExp::DIMENSIONLESS,
            pi_1.div(Scale::from_frac(60, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "arcsec",
            "arcsecond",
            DimExp::DIMENSIONLESS,
            pi_1.div(Scale::from_frac(3600, 1)).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "grad",
            "gradian",
            DimExp::DIMENSIONLESS,
            Scale {
                coeff: Rat::from_frac(1, 200).unwrap(),
                pow10: 0,
                pow2: 0,
                pi_pow: 1,
            },
            false,
            false,
        ),
        &["gon"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "turn",
            "turn",
            DimExp::DIMENSIONLESS,
            Scale {
                coeff: Rat::from_frac(2, 1).unwrap(),
                pow10: 0,
                pow2: 0,
                pi_pow: 1,
            },
            false,
            false,
        ),
        &["rev"],
    );

    // 9. Affine temperatures, logarithmic RF/audio, and fuel economy
    insert_aliases(
        &mut map,
        UnitDef {
            symbol: "°C".into(),
            full_name: "degree Celsius".into(),
            dim: DimExp::TEMP,
            scale: Scale::ONE,
            kind: UnitKind::Affine {
                offset_si: Scale::from_frac(5463, 20),
            },
            allow_si_prefix: false,
            allow_iec_prefix: false,
            context_only: false,
        },
        &["degC", "celsius", "C_temp"],
    );
    insert_aliases(
        &mut map,
        UnitDef {
            symbol: "°F".into(),
            full_name: "degree Fahrenheit".into(),
            dim: DimExp::TEMP,
            scale: Scale::from_frac(5, 9),
            kind: UnitKind::Affine {
                offset_si: Scale::from_frac(45967, 180),
            },
            allow_si_prefix: false,
            allow_iec_prefix: false,
            context_only: false,
        },
        &["degF", "fahrenheit", "F_temp"],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "°R",
            "degree Rankine",
            DimExp::TEMP,
            Scale::from_frac(5, 9),
            false,
            false,
        ),
        &["degR", "rankine"],
    );

    let log_units = [
        (
            "dB",
            "decibel",
            DimExp::DIMENSIONLESS,
            Scale::ONE,
            10,
            &[][..],
        ),
        (
            "bel",
            "bel",
            DimExp::DIMENSIONLESS,
            Scale::ONE,
            1,
            &["B_log"],
        ),
        ("dBm", "decibel-milliwatt", power, Scale::pow10(-3), 10, &[]),
        ("dBW", "decibel-watt", power, Scale::ONE, 10, &[]),
        ("dBV", "decibel-volt", volt, Scale::ONE, 20, &[]),
        (
            "dBu",
            "decibel-0.775V",
            volt,
            Scale::from_frac(774_596_669, 1_000_000_000),
            20,
            &[],
        ),
        (
            "Np",
            "neper",
            DimExp::DIMENSIONLESS,
            Scale::ONE,
            1,
            &["neper"],
        ),
    ];
    for (sym, name, dim, ref_si, factor, aliases) in log_units {
        insert_aliases(
            &mut map,
            UnitDef {
                symbol: sym.into(),
                full_name: name.into(),
                dim,
                scale: Scale::ONE,
                kind: UnitKind::Logarithmic { ref_si, factor },
                allow_si_prefix: false,
                allow_iec_prefix: false,
                context_only: false,
            },
            aliases,
        );
    }

    // Fuel economy: km/L = 10^6 m^-2, mpg = mile / gal_us m^-2, L/100km = 10^-8 m^2 (Reciprocal)
    let mpg_si = mile.div(gal_us).unwrap();
    insert_aliases(
        &mut map,
        linear_def(
            "mpg",
            "mile per gallon",
            DimExp::LENGTH.scale(SmallRat::from_int(-2)),
            mpg_si,
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "mpg_imp",
            "mile per imperial gallon",
            DimExp::LENGTH.scale(SmallRat::from_int(-2)),
            mile.div(gal_imp).unwrap(),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        linear_def(
            "km_L",
            "kilometer per liter",
            DimExp::LENGTH.scale(SmallRat::from_int(-2)),
            Scale::pow10(6),
            false,
            false,
        ),
        &[],
    );
    insert_aliases(
        &mut map,
        UnitDef {
            symbol: "L/100km".into(),
            full_name: "liter per 100 kilometers".into(),
            dim: DimExp::area(),
            scale: Scale::pow10(-8),
            kind: UnitKind::Reciprocal,
            allow_si_prefix: false,
            allow_iec_prefix: false,
            context_only: false,
        },
        &["L_100km"],
    );

    BuiltinCatalog { by_symbol: map }
}

pub fn lookup_unit(sym: &str, allow_context_only: bool) -> Option<UnitDef> {
    if let Some(unit) = lookup_in_table(sym, &BUILTIN_UNITS.by_symbol, true) {
        return (allow_context_only || !unit.context_only).then_some(unit);
    }
    let guard = CUSTOM_UNITS.read().ok()?;
    lookup_in_table(sym, &guard, allow_context_only)
}

fn lookup_in_table(
    sym: &str,
    table: &HashMap<String, UnitDef>,
    allow_context_only: bool,
) -> Option<UnitDef> {
    if let Some(exact) = table.get(sym) {
        if !exact.context_only || allow_context_only {
            return Some(exact.clone());
        }
        return None;
    }
    // Try IEC binary prefixes first (`Ki`..`Yi`), then SI decimal prefixes (`q`..`Q`).
    for &(prefix, pname, p2) in IEC_PREFIXES {
        if let Some(rest) = sym.strip_prefix(prefix)
            && !rest.is_empty()
            && let Some(base) = table.get(rest)
            && base.allow_iec_prefix
        {
            return Some(UnitDef {
                symbol: sym.to_owned(),
                full_name: format!("{pname}{}", base.full_name),
                dim: base.dim,
                scale: base.scale.mul(Scale::pow2(p2))?,
                kind: base.kind,
                allow_si_prefix: false,
                allow_iec_prefix: false,
                context_only: false,
            });
        }
    }
    for &(prefix, pname, p10) in SI_PREFIXES {
        if let Some(rest) = sym.strip_prefix(prefix)
            && !rest.is_empty()
            && let Some(base) = table.get(rest)
            && base.allow_si_prefix
        {
            // Avoid single-char lowercase prefix collisions when prefixed symbol isn't unambiguous?
            //Wait: `da` vs `d` is ordered longest-first (`da` first). Single-char `ms`, `km`, `kW`, `mm` are unambiguous!
            // Keep `kg` special-cased cleanly (`k` + `g` = 10^3 * 10^-3 = 1).
            return Some(UnitDef {
                symbol: sym.to_owned(),
                full_name: format!("{pname}{}", base.full_name),
                dim: base.dim,
                scale: base.scale.mul(Scale::pow10(p10))?,
                kind: base.kind,
                allow_si_prefix: false,
                allow_iec_prefix: false,
                context_only: false,
            });
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct QuantityDim {
    pub dim: DimExp,
    pub scale: Scale,
}

/// Strip LaTeX text/font wrappers like `\text{m}` or `\mathrm{kHz}` while keeping readable
/// Unicode unit symbols intact for display (`µW/cm^2`, `kΩ`).
pub(super) fn strip_latex_unit_wrappers(target: &str) -> String {
    let mut s = target.trim().to_owned();
    for macro_name in [
        r"\text{",
        r"\mathrm{",
        r"\operatorname{",
        r"\mathsf{",
        r"\mathbf{",
    ] {
        while let Some(pos) = s.find(macro_name) {
            let body_start = pos + macro_name.len();
            if let Some(rel_end) = s[body_start..].find('}') {
                let body = s[body_start..body_start + rel_end].trim().to_owned();
                s.replace_range(pos..body_start + rel_end + 1, &body);
            } else {
                break;
            }
        }
    }
    s.replace(r"\cdot", "*")
        .replace(r"\times", "*")
        .replace(r"\,", "")
        .replace(r"\;", "")
        .replace(r"\!", "")
        .replace(r"\ ", " ")
        .trim()
        .to_owned()
}

/// Normalize Unicode/LaTeX unit text into ASCII identifier syntax accepted by `expression::parse`.
pub(super) fn normalize_unit_text(target: &str) -> String {
    strip_latex_unit_wrappers(target)
        .replace(r"\mu ", "u")
        .replace(r"\mu", "u")
        .replace(r"\Omega ", "ohm")
        .replace(r"\Omega", "ohm")
        .replace(['µ', 'μ'], "u")
        .replace('Ω', "ohm")
        .replace('Å', "angstrom")
        .replace(['·', '⋅'], "*")
        .replace('°', "deg")
}

pub fn parse_unit_formula(
    target: &str,
    custom: &HashMap<String, UnitDef>,
) -> Result<QuantityDim, String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("Expected a target unit expression.".into());
    }
    let normalized = normalize_unit_text(trimmed);
    let expr = super::expression::parse(&normalized)
        .map_err(|_| format!("Invalid target unit '{trimmed}'."))?;
    eval_pure_unit_expr(&expr, custom)
}

fn eval_pure_unit_expr(
    expr: &Expr,
    custom: &HashMap<String, UnitDef>,
) -> Result<QuantityDim, String> {
    if expr.1.is_empty() {
        if let Some(n) = Rat::parse_decimal_or_frac(&expr.0)
            && n.num > 0
        {
            return Ok(QuantityDim {
                dim: DimExp::DIMENSIONLESS,
                scale: Scale {
                    coeff: n,
                    pow10: 0,
                    pow2: 0,
                    pi_pow: 0,
                }
                .normalize()
                .ok_or("Unit scale overflow.")?,
            });
        }
        let u = lookup_in_table(&expr.0, &BUILTIN_UNITS.by_symbol, true)
            .or_else(|| lookup_in_table(&expr.0, custom, true))
            .ok_or_else(|| format!("Unknown unit '{}'.", expr.0))?;
        return Ok(QuantityDim {
            dim: u.dim,
            scale: u.scale,
        });
    }
    match (expr.0.as_str(), expr.1.as_slice()) {
        ("*", [a, b]) => {
            let qa = eval_pure_unit_expr(a, custom)?;
            let qb = eval_pure_unit_expr(b, custom)?;
            Ok(QuantityDim {
                dim: qa.dim.checked_add(qb.dim)?,
                scale: qa.scale.mul(qb.scale).ok_or("Unit scale overflow.")?,
            })
        }
        ("/", [a, b]) => {
            let qa = eval_pure_unit_expr(a, custom)?;
            let qb = eval_pure_unit_expr(b, custom)?;
            Ok(QuantityDim {
                dim: qa.dim.checked_sub(qb.dim)?,
                scale: qa.scale.div(qb.scale).ok_or("Unit scale overflow.")?,
            })
        }
        ("^", [base, exp]) => {
            let qb = eval_pure_unit_expr(base, custom)?;
            let e = parse_int_exponent(exp)
                .ok_or_else(|| "Unit exponents must be integers.".to_owned())?;
            Ok(QuantityDim {
                dim: qb.dim.checked_scale(SmallRat::from_int(e as i16))?,
                scale: qb.scale.pow_int(e).ok_or("Unit exponent overflow.")?,
            })
        }
        _ => Err(format!("Unsupported unit expression '{}'.", expr.source())),
    }
}

fn parse_int_exponent(expr: &Expr) -> Option<i32> {
    match (expr.0.as_str(), expr.1.as_slice()) {
        ("neg", [inner]) if inner.1.is_empty() => {
            let v = inner.0.parse::<i32>().ok()?.checked_neg()?;
            (-12..=12).contains(&v).then_some(v)
        }
        (s, []) => {
            let v = s.parse::<i32>().ok()?;
            (-12..=12).contains(&v).then_some(v)
        }
        _ => None,
    }
}

pub fn is_unit_target_expression(rhs: &str) -> bool {
    let trimmed = strip_latex_unit_wrappers(rhs);
    if trimmed.is_empty() {
        return false;
    }
    if parse_special_target(&trimmed).is_some() {
        return true;
    }
    let guard = CUSTOM_UNITS.read().ok();
    let empty = HashMap::new();
    let custom = guard.as_deref().unwrap_or(&empty);
    parse_unit_formula(&trimmed, custom).is_ok()
}

/// Parse special compound targets like `L/100km`, `°C`, `°F`, `degC`, `degF`, `dBm`, `km/h`.
fn parse_special_target(trimmed: &str) -> Option<UnitDef> {
    match trimmed {
        "L/100km" | "l/100km" | "L_100km" => lookup_unit("L/100km", true),
        "km/L" | "km/l" => lookup_unit("km_L", true),
        "°C" | "degC" | "celsius" => lookup_unit("°C", true),
        "°F" | "degF" | "fahrenheit" => lookup_unit("°F", true),
        "°R" | "degR" | "rankine" => lookup_unit("°R", true),
        "dB" | "dBm" | "dBW" | "dBV" | "dBu" | "Np" | "neper" | "bel" => lookup_unit(trimmed, true),
        _ => None,
    }
}

// Keep the unit and its entire exponent inside the quantity. Parentheses
// around the exponent must not cause the coefficient to be raised as well.
fn unit_power_end(input: &str) -> Option<usize> {
    let mut tail = input;
    while let Some(power) = tail.trim_start().strip_prefix('^') {
        let power = power.trim_start();
        let atom = power.strip_prefix(['-', '+']).unwrap_or(power).trim_start();
        let len = if atom.starts_with('(') {
            super::expression::find_matching_paren(atom, 0).ok()? + 1
        } else if let Some(n) = number_len(atom) {
            n
        } else {
            let name = atom
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                .count();
            if name == 0 {
                return None;
            }
            name
        };
        tail = &atom[len..];
    }
    Some(input.len() - tail.len())
}

/// Consume a contiguous unit chain starting at `slice`, such as `m`, `m^2`, `km/h`, `kg*m/s^2`.
/// Returns `(bytes_consumed, encoded_expr)` where each unit atom is tagged `unit__<encoded>`.
fn consume_unit_chain(
    slice: &str,
    scope: &Scope,
    bound: &[String],
    allow_single_ctx: bool,
) -> Option<(usize, String)> {
    let (mut pos, first_sym) = match_unit_atom_at(slice, scope, bound)?;
    if slice[pos..].starts_with('(') {
        return None;
    }
    let mut encoded = format!("unit__{}", encode_unit_marker(&first_sym));
    let mut is_compound = false;
    loop {
        let power = unit_power_end(&slice[pos..])?;
        encoded.push_str(&slice[pos..pos + power]);
        pos += power;
        // Only attached chains are part of this quantity. A bound name
        // ends the chain even when it also names a unit (e.g. t for tonne).
        let Some(op @ (b'/' | b'*')) = slice.as_bytes().get(pos) else {
            break;
        };
        let Some((len, sym)) = match_unit_atom_at(&slice[pos + 1..], scope, bound) else {
            break;
        };
        if slice[pos + 1 + len..].starts_with('(') {
            break;
        }
        encoded.push(*op as char);
        encoded.push_str("unit__");
        encoded.push_str(&encode_unit_marker(&sym));
        pos += len + 1;
        is_compound = true;
    }
    if !allow_single_ctx
        && !is_compound
        && lookup_unit(&first_sym, true).is_some_and(|u| u.context_only)
    {
        return None;
    }
    Some((pos, encoded))
}

// A quantity with only negative dimensions is printed with a leading
// reciprocal, e.g. "2 1/m" or "2 1/(m*s)". Only consume actual unit
// symbols here so this never turns two consecutive numbers into a product.
fn consume_unit_suffix(
    slice: &str,
    scope: &Scope,
    bound: &[String],
    allow_single_ctx: bool,
) -> Option<(usize, String)> {
    let prefix = if slice.starts_with("1/(") {
        "1/("
    } else if slice.starts_with("1/") {
        "1/"
    } else {
        ""
    };
    let (len, chain) = consume_unit_chain(
        &slice[prefix.len()..],
        scope,
        bound,
        allow_single_ctx || !prefix.is_empty(),
    )?;
    let end = prefix.len() + len;
    if prefix == "1/(" {
        slice[end..].strip_prefix(')')?;
        Some((end + 1, format!("(1/({chain}))")))
    } else {
        Some((end, format!("({prefix}{chain})")))
    }
}

/// Rewrite spaced number-or-paren + unit chain (`32 mi`, `100 km/h`, `100 degC`, `(5 + 3) km`)
/// into explicit multiplication with unambiguous unit tokens `unit__<sym>`.
pub fn desugar_spaced_units(input: &str, scope: &Scope, bound: &[String]) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // Check special leading/embedded unit tokens like `°C`, `°F`, `L/100km`.
    let preprocessed = input
        .replace("°C", " degC")
        .replace("°F", " degF")
        .replace("°R", " degR")
        .replace("L/100km", " L_100km")
        .replace("km/L", " km_L");

    let bytes = preprocessed.as_bytes();
    let mut out = String::with_capacity(preprocessed.len() + 16);
    let mut i = 0usize;
    while i < bytes.len() {
        let start = i;
        let number = number_len(&preprocessed[i..]);
        if let Some(len) = number {
            // A printed rational quantity such as 25/7 ms is one magnitude.
            // In 10 m / 2 s each magnitude has its own suffix.
            i += len;
            if !preprocessed[..start].trim_end().ends_with('^')
                && let Some(den) = preprocessed[i..].trim_start().strip_prefix('/')
                && let Some(den_len) = number_len(den.trim_start())
            {
                i = preprocessed.len() - den.trim_start().len() + den_len;
            }
        } else if bytes[i] == b')' {
            i += 1;
        } else {
            let ch = preprocessed[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }

        let end = i;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if i > end
            && let Some((len, chain)) =
                consume_unit_suffix(&preprocessed[i..], scope, bound, number.is_some())
        {
            // A parenthesized expression already has its own grouping.
            if number.is_some() {
                out.push('(');
            }
            out.push_str(&preprocessed[start..end]);
            out.push('*');
            out.push_str(&chain);
            if number.is_some() {
                out.push(')');
            }
            i += len;
        } else {
            out.push_str(&preprocessed[start..i]);
        }
    }
    out
}

fn match_unit_atom_at(slice: &str, scope: &Scope, bound: &[String]) -> Option<(usize, String)> {
    let first = slice.chars().next()?;
    if !(first.is_alphabetic()
        || first == 'Ω'
        || first == 'Å'
        || first == 'µ'
        || first == 'μ'
        || first == '‰')
    {
        return None;
    }
    let mut len = 0usize;
    for ch in slice.chars() {
        if ch.is_alphanumeric() || matches!(ch, '_' | 'Ω' | 'Å' | 'µ' | 'μ' | '‰') {
            len += ch.len_utf8();
        } else {
            break;
        }
    }
    let token = &slice[..len];
    let is_in_keyword = token == "in"
        && slice[len..]
            .trim_start()
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic());
    if bound.iter().any(|name| name == token)
        || scope.vars.contains_key(token)
        || scope.funcs.contains_key(token)
        || is_in_keyword
        || matches!(
            token,
            "to" | "for" | "wrt" | "where" | "and" | "or" | "not" | "pi" | "e" | "i" | "oo"
        )
    {
        return None;
    }
    lookup_unit(token, true).map(|_| (len, token.to_owned()))
}

pub(super) fn encode_unit_marker(sym: &str) -> String {
    match sym {
        "Ω" => "ohm".into(),
        "Å" => "angstrom".into(),
        "µm" | "μm" => "um".into(),
        "µs" | "μs" => "us".into(),
        "µg" | "μg" => "ug".into(),
        "µA" | "μA" => "uA".into(),
        "µV" | "μV" => "uV".into(),
        "µW" | "μW" => "uW".into(),
        "µF" | "μF" => "uF".into(),
        "µH" | "μH" => "uH".into(),
        "µJ" | "μJ" => "uJ".into(),
        "‰" => "permille".into(),
        _ if sym.starts_with(['µ', 'μ']) => {
            let rest = &sym[sym.chars().next().unwrap().len_utf8()..];
            format!("u{rest}")
        }
        other => other.to_owned(),
    }
}

fn decode_unit_marker(atom: &str) -> Option<&str> {
    atom.strip_prefix("unit__")
}

#[derive(Clone, Debug)]
pub enum TargetMode {
    Auto,
    Explicit {
        display: String,
        latex: String,
        dim: DimExp,
        scale: Scale,
        kind: UnitKind,
    },
}

/// Warning shown when an affine temperature (`°C`/`degC`, `°F`/`degF`) participates in an
/// operation (such as scaling or division) that has no affine meaning and requires converting
/// through Kelvin.
pub const AFFINE_TEMP_KELVIN_WARNING: &str = "This probably doesn't mean what you think it means: Converted to K to make this possible, but this entire calculation may be nonsense";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AffineScale {
    Celsius,
    Fahrenheit,
}

impl AffineScale {
    fn to_target_mode(self) -> TargetMode {
        let sym = match self {
            Self::Celsius => "°C",
            Self::Fahrenheit => "°F",
        };
        let u = lookup_unit(sym, true).expect("built-in affine temperature unit must exist");
        TargetMode::Explicit {
            latex: format_unit_latex(&u.symbol),
            display: u.symbol,
            dim: u.dim,
            scale: u.scale,
            kind: u.kind,
        }
    }
}

fn affine_scale_of(u: &UnitDef) -> Option<AffineScale> {
    match u.symbol.as_str() {
        "°C" | "degC" | "celsius" | "C_temp" => Some(AffineScale::Celsius),
        "°F" | "degF" | "fahrenheit" | "F_temp" => Some(AffineScale::Fahrenheit),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct UnitOutput {
    pub quantity_dim: DimExp,
    pub solve_var: Option<String>,
    pub target: TargetMode,
    pub warning: Option<String>,
}

#[derive(Clone, Debug)]
struct DimTerm {
    ast: Expr,
    dim: DimExp,
    kind: UnitKind,
    /// Multiplicity of absolute affine temperature readings (`0` = linear/interval/Kelvin,
    /// `1` = valid absolute reading or affine average, other = intermediate or scaled reading).
    affine_weight: SmallRat,
    /// True when produced by directly adding two affine temperatures without yet dividing by the count.
    affine_direct_sum: bool,
    /// Source affine scale (`°C` / `°F`) for auto-converting back when no explicit target is given.
    affine_scale: Option<AffineScale>,
    /// True when a questionable affine operation forced conversion through Kelvin.
    affine_warned: bool,
}

impl DimTerm {
    fn linear(ast: Expr, dim: DimExp, kind: UnitKind) -> Self {
        Self {
            ast,
            dim,
            kind,
            affine_weight: SmallRat::ZERO,
            affine_direct_sum: false,
            affine_scale: None,
            affine_warned: false,
        }
    }

    // Scaling an absolute temperature changes its weight in an average.
    // Scaling a fuel-consumption value keeps the reciprocal conversion to mpg.
    fn preserves_kind_when_scaled(&self) -> bool {
        self.kind == UnitKind::Reciprocal || !self.affine_weight.is_zero()
    }

    fn scaled(mut self, scalar: Self, op: &str, scalar_first: bool) -> Result<Self, String> {
        if !self.affine_weight.is_zero() {
            let mut weight = parse_small_rat_expr(&scalar.ast).filter(|r| !r.is_zero());
            if op == "/" {
                weight = weight.and_then(SmallRat::recip);
            }
            if let Some(weight) = weight {
                self.affine_weight = self.affine_weight.mul(weight)?;
                self.affine_direct_sum &= self.affine_weight != SmallRat::ONE;
            } else {
                self = finalize_affine_term(self)?;
                self.affine_weight = SmallRat::ZERO;
                self.affine_direct_sum = false;
                self.affine_warned = true;
            }
        }
        self.affine_warned |= scalar.affine_warned;
        let args = if scalar_first {
            vec![scalar.ast, self.ast]
        } else {
            vec![self.ast, scalar.ast]
        };
        self.ast = Expr(op.into(), args);
        Ok(self)
    }

    fn warns_as_linear(&self) -> bool {
        self.affine_warned || !self.affine_weight.is_zero()
    }

    fn product(self, op: &str, rhs: Self) -> Result<Self, String> {
        if rhs.dim.is_dimensionless() && self.preserves_kind_when_scaled() {
            return self.scaled(rhs, op, false);
        }
        if op == "*" && self.dim.is_dimensionless() && rhs.preserves_kind_when_scaled() {
            return rhs.scaled(self, op, true);
        }
        let left = finalize_affine_term(self)?;
        let right = finalize_affine_term(rhs)?;
        let affine_warned = left.warns_as_linear() || right.warns_as_linear();
        let dim = if op == "*" {
            left.dim.checked_add(right.dim)?
        } else {
            left.dim.checked_sub(right.dim)?
        };
        let ast = Expr(op.into(), vec![left.ast, right.ast]);
        Ok(Self {
            affine_warned,
            ..Self::linear(ast, dim, UnitKind::Linear)
        })
    }
}

/// Linear dimensional constraint `known + var_exp * dim(solve_var)` for equation solving.
#[derive(Clone, Debug)]
struct DimPoly {
    known: DimExp,
    var_exp: SmallRat,
    is_affine: bool,
}

impl DimPoly {
    fn constant(dim: DimExp, is_affine: bool) -> Self {
        Self {
            known: dim,
            var_exp: SmallRat::ZERO,
            is_affine,
        }
    }
    fn is_dimensionless(&self) -> bool {
        self.var_exp.is_zero() && self.known.is_dimensionless()
    }

    fn dimension_at(&self, x: DimExp) -> Result<DimExp, &'static str> {
        self.known.checked_add(x.checked_scale(self.var_exp)?)
    }

    // Both sides of a sum or equation must have the same dimension.
    // With equal coefficients the unknown cancels out. Otherwise the
    // difference determines its dimension, unless an earlier term did.
    fn common_dimension(
        self,
        rhs: Self,
        inferred: &mut Option<DimExp>,
        operation: &str,
    ) -> Result<Self, String> {
        if inferred.is_none() && self.var_exp != rhs.var_exp {
            let known = rhs.known.checked_sub(self.known)?;
            let coefficient = self.var_exp.sub(rhs.var_exp)?;
            *inferred = Some(known.div_rat(coefficient)?);
        }
        let (left, right) = match *inferred {
            Some(x) => (self.dimension_at(x)?, rhs.dimension_at(x)?),
            None => (self.known, rhs.known),
        };
        if left != right {
            return Err(format!(
                "Cannot {operation} {} and {}.",
                left.display_name(),
                right.display_name()
            ));
        }
        Ok(if inferred.is_some() {
            Self::constant(left, self.is_affine)
        } else {
            self
        })
    }

    fn power(
        mut self,
        op: &str,
        exponent: Option<SmallRat>,
        warned: &mut bool,
    ) -> Result<Self, String> {
        if op != "^" || exponent != Some(SmallRat::ONE) {
            *warned |= self.is_affine;
            self.is_affine = false;
        }
        if let Some(r) = exponent {
            self.known = self.known.checked_scale(r)?;
            self.var_exp = self.var_exp.mul(r)?;
        } else if !self.is_dimensionless() {
            return Err(if op == "^" {
                "Exponent on dimensional term must be rational."
            } else {
                "Physical quantity root index must be constant and nonzero."
            }
            .into());
        }
        Ok(self)
    }

    fn sum(self, op: &str, rhs: Self, inferred: &mut Option<DimExp>) -> Result<Self, String> {
        if op == "+" && self.is_affine && rhs.is_affine {
            return Err("Cannot add two absolute temperatures.".into());
        }
        let (verb, is_affine) = if op == "+" {
            ("add", self.is_affine || rhs.is_affine)
        } else {
            ("subtract", self.is_affine && !rhs.is_affine)
        };
        Ok(Self {
            is_affine,
            ..self.common_dimension(rhs, inferred, verb)?
        })
    }
}

pub fn has_any_unit_syntax(expr: &Expr, scope: &Scope) -> bool {
    if has_unambiguous_unit(expr, scope) {
        return true;
    }
    let mut single_letters = Vec::new();
    collect_factor_single_letter_units(expr, scope, &mut single_letters);
    single_letters.len() >= 2
}

struct PhysConstDef {
    symbol: &'static str,
    full_name: &'static str,
    value_str: String,
    dim: DimExp,
    context_only: bool,
}

static CODATA_CONSTANTS: LazyLock<Vec<PhysConstDef>> = LazyLock::new(|| {
    const TSV: &str = include_str!("../science/constants.tsv");
    let mut by_tsv_name: HashMap<&str, &str> = HashMap::new();
    for line in TSV.lines() {
        let mut cols = line.split('\t');
        if let (Some(name), Some(val)) = (cols.next(), cols.next()) {
            by_tsv_name.insert(name.trim(), val.trim());
        }
    }
    let clean_val = |tsv_name: &str, fallback: &str| -> String {
        by_tsv_name
            .get(tsv_name)
            .map(|v| v.replace("...", "").replace(' ', ""))
            .unwrap_or_else(|| fallback.to_owned())
    };
    let d = |l: i16, m: i16, t: i16, i: i16, th: i16, n: i16| -> DimExp {
        DimExp([
            SmallRat::from_int(l),
            SmallRat::from_int(m),
            SmallRat::from_int(t),
            SmallRat::from_int(i),
            SmallRat::from_int(th),
            SmallRat::from_int(n),
            SmallRat::ZERO,
            SmallRat::ZERO,
        ])
    };
    let mut defs = Vec::new();
    let mut push = |symbol: &'static str,
                    full_name: &'static str,
                    tsv_name: &str,
                    fallback: &str,
                    dim: DimExp,
                    context_only: bool| {
        defs.push(PhysConstDef {
            symbol,
            full_name,
            value_str: clean_val(tsv_name, fallback),
            dim,
            context_only,
        });
    };
    push(
        "c_0",
        "speed of light",
        "speed of light in vacuum",
        "299792458",
        d(1, 0, -1, 0, 0, 0),
        false,
    );
    push(
        "c",
        "speed of light",
        "speed of light in vacuum",
        "299792458",
        d(1, 0, -1, 0, 0, 0),
        true,
    );
    push(
        "h",
        "Planck constant",
        "Planck constant",
        "6.62607015e-34",
        d(2, 1, -1, 0, 0, 0),
        true,
    );
    push(
        "hbar",
        "reduced Planck constant",
        "reduced Planck constant",
        "1.054571817e-34",
        d(2, 1, -1, 0, 0, 0),
        false,
    );
    push(
        "G",
        "gravitational constant",
        "Newtonian constant of gravitation",
        "6.67430e-11",
        d(3, -1, -2, 0, 0, 0),
        true,
    );
    push(
        "g_0",
        "standard gravity",
        "standard acceleration of gravity",
        "9.80665",
        d(1, 0, -2, 0, 0, 0),
        false,
    );
    push(
        "gn",
        "standard gravity",
        "standard acceleration of gravity",
        "9.80665",
        d(1, 0, -2, 0, 0, 0),
        false,
    );
    push(
        "k_B",
        "Boltzmann constant",
        "Boltzmann constant",
        "1.380649e-23",
        d(2, 1, -2, 0, -1, 0),
        false,
    );
    push(
        "N_A",
        "Avogadro constant",
        "Avogadro constant",
        "6.02214076e23",
        d(0, 0, 0, 0, 0, -1),
        false,
    );
    push(
        "R_gas",
        "molar gas constant",
        "molar gas constant",
        "8.314462618",
        d(2, 1, -2, 0, -1, -1),
        false,
    );
    push(
        "eps0",
        "vacuum electric permittivity",
        "vacuum electric permittivity",
        "8.8541878188e-12",
        d(-3, -1, 4, 2, 0, 0),
        false,
    );
    push(
        "mu0",
        "vacuum magnetic permeability",
        "vacuum mag. permeability",
        "1.25663706127e-6",
        d(1, 1, -2, -2, 0, 0),
        false,
    );
    push(
        "m_e",
        "electron mass",
        "electron mass",
        "9.1093837139e-31",
        d(0, 1, 0, 0, 0, 0),
        false,
    );
    push(
        "m_p",
        "proton mass",
        "proton mass",
        "1.67262192595e-27",
        d(0, 1, 0, 0, 0, 0),
        false,
    );
    push(
        "q_e",
        "elementary charge",
        "elementary charge",
        "1.602176634e-19",
        d(0, 0, 1, 1, 0, 0),
        false,
    );
    push(
        "sigma_sb",
        "Stefan-Boltzmann constant",
        "Stefan-Boltzmann constant",
        "5.670374419e-8",
        d(0, 1, -3, 0, -4, 0),
        false,
    );
    defs
});

fn lookup_phys_const(
    sym: &str,
    scope: &Scope,
    unit_context: bool,
) -> Option<&'static PhysConstDef> {
    if scope.vars.contains_key(sym) || scope.funcs.contains_key(sym) {
        return None;
    }
    CODATA_CONSTANTS
        .iter()
        .find(|c| c.symbol == sym && (!c.context_only || unit_context))
}

fn has_unambiguous_unit(expr: &Expr, scope: &Scope) -> bool {
    if expr.1.is_empty() {
        if decode_unit_marker(&expr.0).is_some() {
            return true;
        }
        if lookup_phys_const(&expr.0, scope, false).is_some() {
            return true;
        }
        if !scope.vars.contains_key(&expr.0)
            && !scope.funcs.contains_key(&expr.0)
            && let Some(u) = lookup_unit(&expr.0, false)
        {
            return !u.context_only;
        }
        return false;
    }
    expr.1.iter().any(|c| has_unambiguous_unit(c, scope))
}

fn collect_factor_single_letter_units(expr: &Expr, scope: &Scope, out: &mut Vec<String>) {
    if matches!(expr.0.as_str(), "*" | "/") && expr.1.len() == 2 {
        for side in &expr.1 {
            if side.1.is_empty()
                && matches!(side.0.as_str(), "m" | "s" | "g" | "h")
                && !scope.vars.contains_key(&side.0)
                && !scope.funcs.contains_key(&side.0)
                && !out.iter().any(|existing| existing == &side.0)
            {
                out.push(side.0.clone());
            }
        }
    }
    for child in &expr.1 {
        collect_factor_single_letter_units(child, scope, out);
    }
}

// Angles use dimensionless SI radians. Preserve the distinction from other
// dimensionless quantities such as a percentage or a ratio of two masses.
pub(super) fn is_angle(expr: &Expr, scope: &Scope) -> bool {
    match (expr.0.as_str(), expr.1.as_slice()) {
        (atom, []) => resolve_atom_as_unit(atom, scope, true).is_some_and(|u| {
            matches!(
                u.full_name.as_str(),
                "degree" | "arcminute" | "arcsecond" | "gradian" | "turn" | "radian"
            ) || u.full_name.ends_with("radian") && u.symbol.ends_with("rad")
        }),
        ("neg", [inner]) => is_angle(inner, scope),
        ("+" | "-", [a, b]) => is_angle(a, scope) && is_angle(b, scope),
        ("*" | "/", [a, b]) if !has_any_unit_syntax(b, scope) => is_angle(a, scope),
        ("*", [a, b]) if !has_any_unit_syntax(a, scope) => is_angle(b, scope),
        _ => false,
    }
}

fn resolve_atom_as_unit(atom: &str, scope: &Scope, unit_context: bool) -> Option<UnitDef> {
    if let Some(sym) = decode_unit_marker(atom) {
        return lookup_unit(sym, true);
    }
    if scope.vars.contains_key(atom) || scope.funcs.contains_key(atom) {
        return None;
    }
    if matches!(
        atom,
        "pi" | "e" | "i" | "I" | "oo" | "infinity" | "true" | "false"
    ) {
        return None;
    }
    if let Some(u) = lookup_unit(atom, false) {
        return Some(u);
    }
    // In expressions with existing unit context (`10*J/(196x^2)=4*kW/s` or `10*m + 5*s`),
    // single-letter SI units resolve automatically while leaving pure algebra untouched.
    if unit_context && matches!(atom, "m" | "s" | "h" | "g") {
        return lookup_unit(atom, true);
    }
    None
}

/// Analyze and lower an AST that contains physical units into a dimensionless SI AST
/// plus `UnitOutput` formatting metadata, or return `Ok(None)` if no units are present.
pub fn analyze_and_lower(
    expr: &Expr,
    target_clause: Option<&str>,
    scope: &Scope,
) -> Result<Option<(Expr, UnitOutput)>, String> {
    let unit_ctx = target_clause.is_some() || has_any_unit_syntax(expr, scope);
    if !unit_ctx {
        return Ok(None);
    }

    // Check top-level equation `==` or explicit `solve(LHS == RHS, var)` BEFORE target handling
    // so equations like `10*J/(196x^2) = 4*kW/s where x > 0 to us` solve and convert cleanly.
    if expr.0 == "solve" && expr.1.len() == 2 && expr.1[0].0 == "==" && expr.1[1].1.is_empty() {
        let var = &expr.1[1].0;
        let eq = &expr.1[0];
        let (lowered_eq, x_dim, eq_warned) =
            lower_equation_with_unknown(&eq.1[0], &eq.1[1], Some(var), scope)?;
        let target = if let Some(target_str) = target_clause {
            let t = parse_target_spec(target_str)?;
            if x_dim != target_dim(&t) {
                return Err(format!(
                    "Cannot convert {} to {}.",
                    x_dim.display_name(),
                    target_dim(&t).display_name()
                ));
            }
            t
        } else {
            TargetMode::Auto
        };
        let solved = Expr("solve".into(), vec![lowered_eq, expr.1[1].clone()]);
        return Ok(Some((
            solved,
            UnitOutput {
                quantity_dim: x_dim,
                solve_var: Some(var.clone()),
                target,
                warning: eq_warned.then(|| AFFINE_TEMP_KELVIN_WARNING.to_owned()),
            },
        )));
    }

    if expr.0 == "==" && expr.1.len() == 2 {
        // Count unknown free variables (excluding resolved units!).
        let mut vars = Vec::new();
        collect_non_unit_vars(expr, scope, true, &mut vars);
        if vars.len() > 1 {
            return Err(format!(
                "Multiple unknowns ({}): specify \"solve ... for {}\"",
                vars.join(", "),
                vars[0]
            ));
        }
        let solve_var = if vars.len() == 1 {
            Some(vars[0].clone())
        } else {
            None
        };
        let (lowered_eq, x_dim, eq_warned) =
            lower_equation_with_unknown(&expr.1[0], &expr.1[1], solve_var.as_deref(), scope)?;
        let warning = eq_warned.then(|| AFFINE_TEMP_KELVIN_WARNING.to_owned());
        if let Some(v) = solve_var {
            let target = if let Some(target_str) = target_clause {
                let t = parse_target_spec(target_str)?;
                if x_dim != target_dim(&t) {
                    return Err(format!(
                        "Cannot convert {} to {}.",
                        x_dim.display_name(),
                        target_dim(&t).display_name()
                    ));
                }
                t
            } else {
                TargetMode::Auto
            };
            let solved = Expr(
                "solve".into(),
                vec![lowered_eq, Expr(v.clone(), Vec::new())],
            );
            return Ok(Some((
                solved,
                UnitOutput {
                    quantity_dim: x_dim,
                    solve_var: Some(v),
                    target,
                    warning,
                },
            )));
        }
        if let Some(target_str) = target_clause {
            let t = parse_target_spec(target_str)?;
            return Err(format!(
                "Cannot convert equation result to {}.",
                target_dim(&t).display_name()
            ));
        }
        return Ok(Some((
            lowered_eq,
            UnitOutput {
                quantity_dim: DimExp::DIMENSIONLESS,
                solve_var: None,
                target: TargetMode::Auto,
                warning,
            },
        )));
    }

    if let Some(target_str) = target_clause {
        let target = parse_target_spec(target_str)?;
        let term = finalize_affine_term(lower_dim_expr(expr, scope, true)?)?;
        let warning = term
            .affine_warned
            .then(|| AFFINE_TEMP_KELVIN_WARNING.to_owned());
        let converted_ast = convert_si_term_to_target(term, &target)?;
        let out = UnitOutput {
            quantity_dim: target_dim(&target),
            solve_var: None,
            target,
            warning,
        };
        return Ok(Some((converted_ast, out)));
    }

    let term = finalize_affine_term(lower_dim_expr(expr, scope, true)?)?;
    let warning = term
        .affine_warned
        .then(|| AFFINE_TEMP_KELVIN_WARNING.to_owned());
    if term.dim == DimExp::TEMP
        && let Some(affine_scale) = term.affine_scale
    {
        let target = affine_scale.to_target_mode();
        let converted_ast = convert_si_term_to_target(term, &target)?;
        return Ok(Some((
            converted_ast,
            UnitOutput {
                quantity_dim: DimExp::TEMP,
                solve_var: None,
                target,
                warning,
            },
        )));
    }
    Ok(Some((
        term.ast,
        UnitOutput {
            quantity_dim: term.dim,
            solve_var: None,
            target: TargetMode::Auto,
            warning,
        },
    )))
}

pub fn collect_non_unit_vars(expr: &Expr, scope: &Scope, unit_ctx: bool, out: &mut Vec<String>) {
    if expr.1.is_empty() {
        if resolve_atom_as_unit(&expr.0, scope, unit_ctx).is_none()
            && is_variable(&expr.0)
            && !out.iter().any(|v| v == &expr.0)
        {
            out.push(expr.0.clone());
        }
        return;
    }
    if let Some(binder) = expr.binder() {
        let mut inner = Vec::new();
        collect_non_unit_vars(&expr.1[0], scope, unit_ctx, &mut inner);
        for v in inner {
            if v != binder.0 && !out.iter().any(|e| e == &v) {
                out.push(v);
            }
        }
        for c in &expr.1[1..] {
            collect_non_unit_vars(c, scope, unit_ctx, out);
        }
    } else {
        for c in &expr.1 {
            collect_non_unit_vars(c, scope, unit_ctx, out);
        }
    }
}

fn target_dim(mode: &TargetMode) -> DimExp {
    match mode {
        TargetMode::Auto => DimExp::DIMENSIONLESS,
        TargetMode::Explicit { dim, .. } => *dim,
    }
}

fn parse_target_spec(target_str: &str) -> Result<TargetMode, String> {
    let trimmed = strip_latex_unit_wrappers(target_str);
    if let Some(special) = parse_special_target(&trimmed) {
        let latex = format_unit_latex(&special.symbol);
        return Ok(TargetMode::Explicit {
            display: special.symbol,
            latex,
            dim: special.dim,
            scale: special.scale,
            kind: special.kind,
        });
    }
    let normalized = normalize_unit_text(&trimmed);
    let guard = CUSTOM_UNITS.read().ok();
    let empty = HashMap::new();
    let custom = guard.as_deref().unwrap_or(&empty);
    // If target is a single registered unit token, preserve its UnitKind too.
    if let Some(single) = lookup_in_table(&normalized, &BUILTIN_UNITS.by_symbol, true)
        .or_else(|| lookup_in_table(&normalized, custom, true))
    {
        return Ok(TargetMode::Explicit {
            latex: format_unit_latex(&trimmed),
            display: trimmed,
            dim: single.dim,
            scale: single.scale,
            kind: single.kind,
        });
    }
    let q = parse_unit_formula(&trimmed, custom)?;
    Ok(TargetMode::Explicit {
        display: trimmed.clone(),
        latex: format_unit_latex(&trimmed),
        dim: q.dim,
        scale: q.scale,
        kind: UnitKind::Linear,
    })
}

fn convert_si_term_to_target(term: DimTerm, target: &TargetMode) -> Result<Expr, String> {
    let TargetMode::Explicit {
        dim: target_dim,
        scale: target_scale,
        kind: target_kind,
        ..
    } = target
    else {
        return Ok(term.ast);
    };
    let lhs_si = term.ast;
    match (term.kind, *target_kind) {
        // Reciprocal fuel economy: mpg <-> L/100km
        (UnitKind::Linear, UnitKind::Reciprocal)
            if term.dim == DimExp::LENGTH.scale(SmallRat::from_int(-2)) =>
        {
            // SI [L^-2] value `v` -> reciprocal `1 / (v * target_scale)`
            let denom = Expr("*".into(), vec![lhs_si, target_scale.to_expr()]);
            Ok(Expr("/".into(), vec![Expr("1".into(), Vec::new()), denom]))
        }
        (UnitKind::Reciprocal, UnitKind::Linear)
            if *target_dim == DimExp::LENGTH.scale(SmallRat::from_int(-2)) =>
        {
            // `lhs_si` holds `val_L100km * 10^-8` in `[L^2]` -> `1 / (lhs_si * target_scale)`
            let denom = Expr("*".into(), vec![lhs_si, target_scale.to_expr()]);
            Ok(Expr("/".into(), vec![Expr("1".into(), Vec::new()), denom]))
        }
        // Logarithmic power / voltage ratio: W <-> dBm/dBW, V <-> dBV/dBu
        (_, UnitKind::Logarithmic { ref_si, factor }) => {
            if term.dim != *target_dim {
                return Err(format!(
                    "Cannot convert {} to {}.",
                    term.dim.display_name(),
                    target_dim.display_name()
                ));
            }
            let ratio = Expr("/".into(), vec![lhs_si, ref_si.to_expr()]);
            if factor == 1
                && matches!(target, TargetMode::Explicit { display, .. } if display == "Np" || display == "neper")
            {
                Ok(Expr("ln".into(), vec![ratio]))
            } else {
                let log10 = Expr("log".into(), vec![ratio, Expr("10".into(), Vec::new())]);
                Ok(if factor == 1 {
                    log10
                } else {
                    Expr(
                        "*".into(),
                        vec![Expr(factor.to_string(), Vec::new()), log10],
                    )
                })
            }
        }
        // Affine temperature target: K -> degC / degF
        (_, UnitKind::Affine { offset_si }) => {
            if term.dim != DimExp::TEMP {
                return Err(format!(
                    "Cannot convert {} to temperature.",
                    term.dim.display_name()
                ));
            }
            let diff = Expr("-".into(), vec![lhs_si, offset_si.to_expr()]);
            if target_scale.is_one() {
                Ok(diff)
            } else {
                Ok(Expr("/".into(), vec![diff, target_scale.to_expr()]))
            }
        }
        // Linear target (including converting `100 degC to K` or `100 degC - 20 degC to degR`)
        _ => {
            if term.dim != *target_dim {
                return Err(format!(
                    "Cannot convert {} to {}.",
                    term.dim.display_name(),
                    target_dim.display_name()
                ));
            }
            if target_scale.is_one() {
                Ok(lhs_si)
            } else {
                Ok(Expr("/".into(), vec![lhs_si, target_scale.to_expr()]))
            }
        }
    }
}

fn finalize_affine_term(mut term: DimTerm) -> Result<DimTerm, String> {
    if term.affine_direct_sum
        && term.affine_weight != SmallRat::ONE
        && !term.affine_weight.is_zero()
    {
        return Err("Cannot add two absolute temperatures.".into());
    }
    if !term.affine_weight.is_zero() && term.affine_weight != SmallRat::ONE {
        term.affine_warned = true;
        term.affine_weight = SmallRat::ZERO;
    }
    Ok(term)
}

fn unwrap_list_arg_exprs(args: &[Expr]) -> &[Expr] {
    if args.len() == 1 && args[0].0 == "list" {
        &args[0].1
    } else if args.len() == 1
        && args[0].0 == "vector"
        && args[0].1.len() == 1
        && args[0].1[0].0 == "list"
    {
        &args[0].1[0].1
    } else {
        args
    }
}

fn lower_dim_expr(expr: &Expr, scope: &Scope, unit_context: bool) -> Result<DimTerm, String> {
    if expr.1.is_empty() {
        if decode_unit_marker(&expr.0).is_none()
            && let Some(pc) = lookup_phys_const(&expr.0, scope, unit_context)
        {
            return Ok(DimTerm::linear(
                Expr(pc.value_str.clone(), vec![]),
                pc.dim,
                UnitKind::Linear,
            ));
        }
        if let Some(u) = resolve_atom_as_unit(&expr.0, scope, unit_context) {
            return Ok(match u.kind {
                UnitKind::Affine { offset_si } => DimTerm {
                    ast: offset_si.to_expr(),
                    dim: u.dim,
                    kind: UnitKind::Affine { offset_si },
                    affine_weight: SmallRat::ONE,
                    affine_direct_sum: false,
                    affine_scale: affine_scale_of(&u),
                    affine_warned: false,
                },
                UnitKind::Logarithmic { ref_si, factor } => DimTerm::linear(
                    ref_si.to_expr(),
                    u.dim,
                    UnitKind::Logarithmic { ref_si, factor },
                ),
                _ => DimTerm::linear(u.scale.to_expr(), u.dim, u.kind),
            });
        }
        return Ok(DimTerm::linear(
            expr.clone(),
            DimExp::DIMENSIONLESS,
            UnitKind::Linear,
        ));
    }

    match (expr.0.as_str(), expr.1.as_slice()) {
        ("neg", [a]) => {
            // Push unary minus inside `<num> * <affine_temp|log_unit>` so `-40 degC` lowers
            // to `(-40) + 273.15 = 233.15 K` (not `-(40 + 273.15)`) and `-3 dB` to `10^(-3/10)`.
            if a.0 == "*"
                && a.1.len() == 2
                && a.1[1].1.is_empty()
                && let Some(u) = resolve_atom_as_unit(&a.1[1].0, scope, unit_context)
                && matches!(
                    u.kind,
                    UnitKind::Affine { .. } | UnitKind::Logarithmic { .. }
                )
                && !has_any_unit_syntax(&a.1[0], scope)
            {
                let rewritten = Expr(
                    "*".into(),
                    vec![Expr("neg".into(), vec![a.1[0].clone()]), a.1[1].clone()],
                );
                return lower_dim_expr(&rewritten, scope, unit_context);
            }
            let ta = lower_dim_expr(a, scope, unit_context)?;
            Ok(DimTerm {
                ast: Expr("neg".into(), vec![ta.ast]),
                affine_weight: SmallRat {
                    num: ta.affine_weight.num.checked_neg().ok_or(EXPONENT_RANGE)?,
                    den: ta.affine_weight.den,
                },
                ..ta
            })
        }
        ("abs", [a]) => {
            let mut ta = finalize_affine_term(lower_dim_expr(a, scope, unit_context)?)?;
            if !ta.affine_weight.is_zero() {
                ta.affine_warned = true;
                ta.affine_weight = SmallRat::ZERO;
            }
            Ok(DimTerm {
                ast: Expr("abs".into(), vec![ta.ast]),
                ..ta
            })
        }
        ("*", [a, b]) => {
            // Handle `<value> * <affine_temp>` (`100 * degC`) or `<value> * <log_unit>` (`30 * dBm`)!
            if b.1.is_empty()
                && let Some(u) = resolve_atom_as_unit(&b.0, scope, unit_context)
            {
                match u.kind {
                    UnitKind::Affine { offset_si } if !has_any_unit_syntax(a, scope) => {
                        let ta = lower_dim_expr(a, scope, unit_context)?;
                        let scaled = if u.scale.is_one() {
                            ta.ast
                        } else {
                            Expr("*".into(), vec![ta.ast, u.scale.to_expr()])
                        };
                        return Ok(DimTerm {
                            ast: Expr("+".into(), vec![scaled, offset_si.to_expr()]),
                            dim: u.dim,
                            kind: UnitKind::Affine { offset_si },
                            affine_weight: SmallRat::ONE,
                            affine_direct_sum: false,
                            affine_scale: affine_scale_of(&u),
                            affine_warned: ta.affine_warned,
                        });
                    }
                    UnitKind::Logarithmic { ref_si, factor } if !has_any_unit_syntax(a, scope) => {
                        let ta = lower_dim_expr(a, scope, unit_context)?;
                        let val_si = if factor == 1 && u.symbol == "Np" {
                            Expr("exp".into(), vec![ta.ast])
                        } else {
                            let exp = if factor == 1 {
                                ta.ast
                            } else {
                                Expr(
                                    "/".into(),
                                    vec![ta.ast, Expr(factor.to_string(), Vec::new())],
                                )
                            };
                            let pow = Expr("^".into(), vec![Expr("10".into(), Vec::new()), exp]);
                            if ref_si.is_one() {
                                pow
                            } else {
                                Expr("*".into(), vec![ref_si.to_expr(), pow])
                            }
                        };
                        let kind = if u.dim.is_dimensionless() && u.symbol == "dB" {
                            UnitKind::RelativeDb
                        } else {
                            UnitKind::Linear
                        };
                        return Ok(DimTerm {
                            ast: val_si,
                            dim: u.dim,
                            kind,
                            affine_weight: SmallRat::ZERO,
                            affine_direct_sum: false,
                            affine_scale: None,
                            affine_warned: ta.affine_warned,
                        });
                    }
                    _ => {}
                }
            }
            let ta = lower_dim_expr(a, scope, unit_context)?;
            let tb = lower_dim_expr(b, scope, unit_context)?;
            ta.product("*", tb)
        }
        ("/", [a, b]) => {
            let ta = lower_dim_expr(a, scope, unit_context)?;
            let tb = lower_dim_expr(b, scope, unit_context)?;
            ta.product("/", tb)
        }
        ("+", [a, b]) => {
            let ta = lower_dim_expr(a, scope, unit_context)?;
            let tb = lower_dim_expr(b, scope, unit_context)?;
            let combined_warned = ta.affine_warned || tb.affine_warned;
            // RF decibel gain: `30 dBm + 3 dB`, `0 dBV + 6 dB`, `3 dB + 3 dB`
            match (ta.kind, tb.kind) {
                (UnitKind::RelativeDb, UnitKind::RelativeDb) => {
                    return Ok(DimTerm {
                        ast: Expr("*".into(), vec![ta.ast, tb.ast]),
                        dim: DimExp::DIMENSIONLESS,
                        kind: UnitKind::RelativeDb,
                        affine_weight: SmallRat::ZERO,
                        affine_direct_sum: false,
                        affine_scale: None,
                        affine_warned: combined_warned,
                    });
                }
                (_, UnitKind::RelativeDb) if ta.dim == DimExp::power() => {
                    return Ok(DimTerm {
                        ast: Expr("*".into(), vec![ta.ast, tb.ast]),
                        dim: ta.dim,
                        kind: UnitKind::Linear,
                        affine_weight: SmallRat::ZERO,
                        affine_direct_sum: false,
                        affine_scale: None,
                        affine_warned: combined_warned,
                    });
                }
                (UnitKind::RelativeDb, _) if tb.dim == DimExp::power() => {
                    return Ok(DimTerm {
                        ast: Expr("*".into(), vec![tb.ast, ta.ast]),
                        dim: tb.dim,
                        kind: UnitKind::Linear,
                        affine_weight: SmallRat::ZERO,
                        affine_direct_sum: false,
                        affine_scale: None,
                        affine_warned: combined_warned,
                    });
                }
                (_, UnitKind::RelativeDb) if ta.dim == DimExp::voltage() => {
                    let v_ratio = Expr("sqrt".into(), vec![tb.ast]);
                    return Ok(DimTerm {
                        ast: Expr("*".into(), vec![ta.ast, v_ratio]),
                        dim: ta.dim,
                        kind: UnitKind::Linear,
                        affine_weight: SmallRat::ZERO,
                        affine_direct_sum: false,
                        affine_scale: None,
                        affine_warned: combined_warned,
                    });
                }
                (UnitKind::RelativeDb, _) if tb.dim == DimExp::voltage() => {
                    let v_ratio = Expr("sqrt".into(), vec![ta.ast]);
                    return Ok(DimTerm {
                        ast: Expr("*".into(), vec![tb.ast, v_ratio]),
                        dim: tb.dim,
                        kind: UnitKind::Linear,
                        affine_weight: SmallRat::ZERO,
                        affine_direct_sum: false,
                        affine_scale: None,
                        affine_warned: combined_warned,
                    });
                }
                _ => {}
            }
            if ta.dim != tb.dim {
                return Err(format!(
                    "Cannot add {} and {}.",
                    ta.dim.display_name(),
                    tb.dim.display_name()
                ));
            }
            let w = ta.affine_weight.add(tb.affine_weight)?;
            let both_affine = !ta.affine_weight.is_zero() && !tb.affine_weight.is_zero();
            let direct_sum = if w == SmallRat::ONE || w.is_zero() {
                false
            } else {
                both_affine || ta.affine_direct_sum || tb.affine_direct_sum
            };
            let scale = if w.is_zero() {
                None
            } else {
                ta.affine_scale.or(tb.affine_scale)
            };
            let kind = if w.is_zero() {
                UnitKind::Linear
            } else if matches!(ta.kind, UnitKind::Affine { .. }) {
                ta.kind
            } else if matches!(tb.kind, UnitKind::Affine { .. }) {
                tb.kind
            } else {
                UnitKind::Linear
            };
            Ok(DimTerm {
                ast: Expr("+".into(), vec![ta.ast, tb.ast]),
                dim: ta.dim,
                kind,
                affine_weight: w,
                affine_direct_sum: direct_sum,
                affine_scale: scale,
                affine_warned: combined_warned,
            })
        }
        ("-", [a, b]) => {
            let ta = lower_dim_expr(a, scope, unit_context)?;
            let tb = lower_dim_expr(b, scope, unit_context)?;
            let combined_warned = ta.affine_warned || tb.affine_warned;
            // RF decibel attenuation: `30 dBm - 3 dB`, `0 dBV - 6 dB`, `10 dB - 3 dB`
            match (ta.kind, tb.kind) {
                (UnitKind::RelativeDb, UnitKind::RelativeDb) => {
                    return Ok(DimTerm {
                        ast: Expr("/".into(), vec![ta.ast, tb.ast]),
                        dim: DimExp::DIMENSIONLESS,
                        kind: UnitKind::RelativeDb,
                        affine_weight: SmallRat::ZERO,
                        affine_direct_sum: false,
                        affine_scale: None,
                        affine_warned: combined_warned,
                    });
                }
                (_, UnitKind::RelativeDb) if ta.dim == DimExp::power() => {
                    return Ok(DimTerm {
                        ast: Expr("/".into(), vec![ta.ast, tb.ast]),
                        dim: ta.dim,
                        kind: UnitKind::Linear,
                        affine_weight: SmallRat::ZERO,
                        affine_direct_sum: false,
                        affine_scale: None,
                        affine_warned: combined_warned,
                    });
                }
                (_, UnitKind::RelativeDb) if ta.dim == DimExp::voltage() => {
                    let v_ratio = Expr("sqrt".into(), vec![tb.ast]);
                    return Ok(DimTerm {
                        ast: Expr("/".into(), vec![ta.ast, v_ratio]),
                        dim: ta.dim,
                        kind: UnitKind::Linear,
                        affine_weight: SmallRat::ZERO,
                        affine_direct_sum: false,
                        affine_scale: None,
                        affine_warned: combined_warned,
                    });
                }
                _ => {}
            }
            if ta.dim != tb.dim {
                return Err(format!(
                    "Cannot subtract {} and {}.",
                    ta.dim.display_name(),
                    tb.dim.display_name()
                ));
            }
            let w = ta.affine_weight.sub(tb.affine_weight)?;
            let direct_sum = if w == SmallRat::ONE || w.is_zero() {
                false
            } else {
                ta.affine_direct_sum || tb.affine_direct_sum
            };
            let scale = if w.is_zero() {
                None
            } else {
                ta.affine_scale.or(tb.affine_scale)
            };
            let kind = if w.is_zero() {
                UnitKind::Linear
            } else if matches!(ta.kind, UnitKind::Affine { .. }) {
                ta.kind
            } else if matches!(tb.kind, UnitKind::Affine { .. }) {
                tb.kind
            } else {
                UnitKind::Linear
            };
            Ok(DimTerm {
                ast: Expr("-".into(), vec![ta.ast, tb.ast]),
                dim: ta.dim,
                kind,
                affine_weight: w,
                affine_direct_sum: direct_sum,
                affine_scale: scale,
                affine_warned: combined_warned,
            })
        }
        ("^", [base, exp]) => {
            let tb = finalize_affine_term(lower_dim_expr(base, scope, unit_context)?)?;
            let te = finalize_affine_term(lower_dim_expr(exp, scope, unit_context)?)?;
            if !te.dim.is_dimensionless() {
                return Err("Exponent must be dimensionless.".into());
            }
            let exp_rat = parse_small_rat_expr(&te.ast);
            let dim = if tb.dim.is_dimensionless() {
                DimExp::DIMENSIONLESS
            } else if let Some(r) = exp_rat {
                tb.dim.checked_scale(r)?
            } else {
                return Err("Physical quantity exponent must be a rational constant.".into());
            };
            let is_identity = exp_rat == Some(SmallRat::ONE);
            let affine_warned = tb.affine_warned
                || te.affine_warned
                || (!tb.affine_weight.is_zero() && !is_identity);
            Ok(DimTerm {
                ast: Expr("^".into(), vec![tb.ast, te.ast]),
                dim,
                kind: if is_identity {
                    tb.kind
                } else {
                    UnitKind::Linear
                },
                affine_weight: if is_identity {
                    tb.affine_weight
                } else {
                    SmallRat::ZERO
                },
                affine_direct_sum: false,
                affine_scale: if is_identity { tb.affine_scale } else { None },
                affine_warned,
            })
        }
        ("sqrt", [a]) => {
            let ta = finalize_affine_term(lower_dim_expr(a, scope, unit_context)?)?;
            let affine_warned = ta.warns_as_linear();
            Ok(DimTerm {
                ast: Expr("sqrt".into(), vec![ta.ast]),
                dim: ta.dim.checked_scale(SmallRat::from_frac(1, 2).unwrap())?,
                kind: UnitKind::Linear,
                affine_weight: SmallRat::ZERO,
                affine_direct_sum: false,
                affine_scale: None,
                affine_warned,
            })
        }
        ("nthroot", [a, n]) => {
            let ta = finalize_affine_term(lower_dim_expr(a, scope, unit_context)?)?;
            let tn = finalize_affine_term(lower_dim_expr(n, scope, unit_context)?)?;
            if !tn.dim.is_dimensionless() {
                return Err("Root index must be dimensionless.".into());
            }
            let dim = if ta.dim.is_dimensionless() {
                DimExp::DIMENSIONLESS
            } else if let Some(r) = parse_small_rat_expr(&tn.ast).and_then(|r| r.recip()) {
                ta.dim.checked_scale(r)?
            } else {
                return Err("Physical quantity root index must be constant.".into());
            };
            let affine_warned = ta.warns_as_linear() || tn.affine_warned;
            Ok(DimTerm {
                ast: Expr("nthroot".into(), vec![ta.ast, tn.ast]),
                dim,
                kind: UnitKind::Linear,
                affine_weight: SmallRat::ZERO,
                affine_direct_sum: false,
                affine_scale: None,
                affine_warned,
            })
        }
        ("<" | "<=" | ">" | ">=" | "!=", [a, b]) => {
            let ta = finalize_affine_term(lower_dim_expr(a, scope, unit_context)?)?;
            let tb = finalize_affine_term(lower_dim_expr(b, scope, unit_context)?)?;
            if ta.dim != tb.dim {
                return Err(format!(
                    "Cannot compare {} and {}.",
                    ta.dim.display_name(),
                    tb.dim.display_name()
                ));
            }
            Ok(DimTerm {
                ast: Expr(expr.0.clone(), vec![ta.ast, tb.ast]),
                dim: DimExp::DIMENSIONLESS,
                kind: UnitKind::Linear,
                affine_weight: SmallRat::ZERO,
                affine_direct_sum: false,
                affine_scale: None,
                affine_warned: ta.affine_warned || tb.affine_warned,
            })
        }
        ("mean" | "avg", args) => {
            let items = unwrap_list_arg_exprs(args);
            if items.is_empty() {
                return Err(format!("{} requires at least one value.", expr.0));
            }
            let mut terms = Vec::with_capacity(items.len());
            for item in items {
                terms.push(finalize_affine_term(lower_dim_expr(
                    item,
                    scope,
                    unit_context,
                )?)?);
            }
            let first = &terms[0];
            for t in &terms[1..] {
                if t.dim != first.dim {
                    return Err(format!(
                        "Cannot average {} and {}.",
                        first.dim.display_name(),
                        t.dim.display_name()
                    ));
                }
            }
            let all_affine = terms.iter().all(|t| !t.affine_weight.is_zero());
            let any_warned = terms.iter().any(|t| t.affine_warned);
            let affine_scale = terms.iter().find_map(|t| t.affine_scale);
            let dim = first.dim;
            let kind = first.kind;
            let n = terms.len() as i128;
            let sum_ast = terms
                .into_iter()
                .map(|t| t.ast)
                .reduce(|acc, e| Expr("+".into(), vec![acc, e]))
                .unwrap();
            let ast = if n == 1 {
                sum_ast
            } else {
                Expr("/".into(), vec![sum_ast, int_expr(n)])
            };
            Ok(DimTerm {
                ast,
                dim,
                kind,
                affine_weight: if all_affine {
                    SmallRat::ONE
                } else {
                    SmallRat::ZERO
                },
                affine_direct_sum: false,
                affine_scale,
                affine_warned: any_warned,
            })
        }
        ("min" | "max", args) => {
            let items = unwrap_list_arg_exprs(args);
            if items.is_empty() {
                return Err(format!("{} requires at least one value.", expr.0));
            }
            let mut terms = Vec::with_capacity(items.len());
            for item in items {
                terms.push(finalize_affine_term(lower_dim_expr(
                    item,
                    scope,
                    unit_context,
                )?)?);
            }
            let first = &terms[0];
            for t in &terms[1..] {
                if t.dim != first.dim {
                    return Err(format!(
                        "Cannot compare {} and {}.",
                        first.dim.display_name(),
                        t.dim.display_name()
                    ));
                }
            }
            let any_warned = terms.iter().any(|t| t.affine_warned);
            let affine_scale = terms.iter().find_map(|t| t.affine_scale);
            let dim = first.dim;
            let kind = first.kind;
            let affine_weight = first.affine_weight;
            let lowered_args = terms.into_iter().map(|t| t.ast).collect();
            Ok(DimTerm {
                ast: Expr(expr.0.clone(), lowered_args),
                dim,
                kind,
                affine_weight,
                affine_direct_sum: false,
                affine_scale,
                affine_warned: any_warned,
            })
        }
        ("median", args) => {
            let items = unwrap_list_arg_exprs(args);
            if items.is_empty() {
                return Err("median requires at least one value.".into());
            }
            let mut terms = Vec::with_capacity(items.len());
            for item in items {
                terms.push(finalize_affine_term(lower_dim_expr(
                    item,
                    scope,
                    unit_context,
                )?)?);
            }
            let first = &terms[0];
            for t in &terms[1..] {
                if t.dim != first.dim {
                    return Err(format!(
                        "Cannot compute median of {} and {}.",
                        first.dim.display_name(),
                        t.dim.display_name()
                    ));
                }
            }
            let any_warned = terms.iter().any(|t| t.affine_warned);
            let affine_scale = terms.iter().find_map(|t| t.affine_scale);
            let dim = first.dim;
            let kind = first.kind;
            let affine_weight = first.affine_weight;
            let mut valued: Vec<(f64, Expr)> = Vec::with_capacity(terms.len());
            for t in terms {
                let v = super::check::value(&t.ast, "", 0.0)
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| "median requires finite numeric arguments.".to_owned())?;
                valued.push((v, t.ast));
            }
            valued.sort_by(|a, b| a.0.total_cmp(&b.0));
            let n = valued.len();
            let ast = if n % 2 == 1 {
                valued.swap_remove(n / 2).1
            } else {
                let hi = valued.swap_remove(n / 2).1;
                let lo = valued.swap_remove(n / 2 - 1).1;
                Expr(
                    "/".into(),
                    vec![Expr("+".into(), vec![lo, hi]), int_expr(2)],
                )
            };
            Ok(DimTerm {
                ast,
                dim,
                kind,
                affine_weight,
                affine_direct_sum: false,
                affine_scale,
                affine_warned: any_warned,
            })
        }
        (fn_name, args) => {
            let mut lowered_args = Vec::with_capacity(args.len());
            let mut any_warned = false;
            for arg in args {
                let ta = finalize_affine_term(lower_dim_expr(arg, scope, unit_context)?)?;
                any_warned |= ta.affine_warned;
                if !ta.dim.is_dimensionless() && !matches!(fn_name, "list" | "set") {
                    return Err(format!(
                        "Function '{fn_name}' requires dimensionless argument, got {}.",
                        ta.dim.display_name()
                    ));
                }
                lowered_args.push(ta.ast);
            }
            Ok(DimTerm {
                ast: Expr(fn_name.to_owned(), lowered_args),
                dim: DimExp::DIMENSIONLESS,
                kind: UnitKind::Linear,
                affine_weight: SmallRat::ZERO,
                affine_direct_sum: false,
                affine_scale: None,
                affine_warned: any_warned,
            })
        }
    }
}

fn parse_small_rat_expr(expr: &Expr) -> Option<SmallRat> {
    let value = super::expression::exact_constant(expr)?;
    Some(SmallRat {
        num: value.numer().to_i16()?,
        den: value.denom().to_i16()?,
    })
}

fn is_zero_literal(expr: &Expr) -> bool {
    match (expr.0.as_str(), expr.1.as_slice()) {
        ("neg", [inner]) => is_zero_literal(inner),
        // A nonzero coefficient can underflow when parsed as f64.
        (s, []) => Rat::parse_decimal_or_frac(s).is_some_and(|value| value.num == 0),
        _ => false,
    }
}

fn lower_dim_poly(
    expr: &Expr,
    solve_var: Option<&str>,
    scope: &Scope,
    inferred: &mut Option<DimExp>,
    warned: &mut bool,
) -> Result<(Expr, DimPoly), String> {
    let has_unknown = solve_var.is_some_and(|v| expr.has_free(v));
    let op = expr.0.as_str();
    let (args, poly) = match (op, expr.1.as_slice()) {
        (_, []) if has_unknown => {
            return Ok((
                expr.clone(),
                DimPoly {
                    known: DimExp::DIMENSIONLESS,
                    var_exp: SmallRat::ONE,
                    is_affine: false,
                },
            ));
        }
        ("neg" | "abs" | "sqrt", [arg]) if has_unknown => {
            let (ast, mut poly) = lower_dim_poly(arg, solve_var, scope, inferred, warned)?;
            if op == "sqrt" {
                poly = poly.power(op, SmallRat::from_frac(1, 2), warned)?;
            } else if op == "abs" {
                *warned |= poly.is_affine;
                poly.is_affine = false;
            }
            (vec![ast], poly)
        }
        ("*" | "/" | "+" | "-" | "^" | "nthroot", [a, b]) if has_unknown => {
            let (left, pa) = lower_dim_poly(a, solve_var, scope, inferred, warned)?;
            let (right, pb) = lower_dim_poly(b, solve_var, scope, inferred, warned)?;
            let poly = match op {
                "+" | "-" => pa.sum(op, pb, inferred)?,
                "*" | "/" => {
                    *warned |= pa.is_affine || pb.is_affine;
                    let (known, var_exp) = if op == "*" {
                        (pa.known.checked_add(pb.known)?, pa.var_exp.add(pb.var_exp)?)
                    } else {
                        (pa.known.checked_sub(pb.known)?, pa.var_exp.sub(pb.var_exp)?)
                    };
                    DimPoly {
                        known,
                        var_exp,
                        is_affine: false,
                    }
                }
                _ => {
                    if !pb.is_dimensionless() {
                        let name = if op == "^" { "Exponent" } else { "Root index" };
                        return Err(format!("{name} must be dimensionless."));
                    }
                    let mut exponent = parse_small_rat_expr(&right);
                    if op == "nthroot" {
                        exponent = exponent.and_then(SmallRat::recip);
                    }
                    pa.power(op, exponent, warned)?
                }
            };
            (vec![left, right], poly)
        }
        // Constant subexpressions still need the ordinary affine temperature checks.
        _ => {
            let t = finalize_affine_term(lower_dim_expr(expr, scope, true)?)?;
            *warned |= t.affine_warned;
            return Ok((t.ast, DimPoly::constant(t.dim, !t.affine_weight.is_zero())));
        }
    };
    Ok((Expr(expr.0.clone(), args), poly))
}

fn lower_equation_with_unknown(
    lhs: &Expr,
    rhs: &Expr,
    solve_var: Option<&str>,
    scope: &Scope,
) -> Result<(Expr, DimExp, bool), String> {
    let mut inferred = None;
    let mut warned = false;
    let (left, a) = lower_dim_poly(lhs, solve_var, scope, &mut inferred, &mut warned)?;
    let (right, b) = lower_dim_poly(rhs, solve_var, scope, &mut inferred, &mut warned)?;
    // A bare zero can balance any dimension in an equation.
    if !is_zero_literal(&left) && !is_zero_literal(&right) {
        a.common_dimension(b, &mut inferred, "equate")?;
    }
    Ok((
        Expr("==".into(), vec![left, right]),
        inferred.unwrap_or(DimExp::DIMENSIONLESS),
        warned,
    ))
}

/// Choose a readable auto-prefixed unit `(symbol, si_scale_of_unit)` for `(dim, si_magnitude)`.
pub fn choose_auto_unit(dim: DimExp, mag: f64) -> (String, Scale) {
    if dim.is_dimensionless() {
        return (String::new(), Scale::ONE);
    }
    let abs = if mag.is_finite() && mag > 0.0 {
        mag
    } else {
        1.0
    };

    // Time: choose clean sub-second SI prefixes or minutes/hours/days.
    if dim == DimExp::TIME {
        return if abs < 1e-12 {
            ("fs".into(), Scale::pow10(-15))
        } else if abs < 1e-9 {
            ("ps".into(), Scale::pow10(-12))
        } else if abs < 1e-6 {
            ("ns".into(), Scale::pow10(-9))
        } else if abs < 1e-3 {
            ("µs".into(), Scale::pow10(-6))
        } else if abs < 1.0 {
            ("ms".into(), Scale::pow10(-3))
        } else {
            ("s".into(), Scale::ONE)
        };
    }

    // SI prefixable canonical derived/base units
    let si_unit: Option<(&str, bool)> = if dim == DimExp::LENGTH {
        Some(("m", true))
    } else if dim == DimExp::MASS {
        // SI base is kg (= 10^3 g)
        if abs >= 1000.0 {
            return ("tonne".into(), Scale::pow10(3));
        } else if abs < 1.0 {
            let scaled_g = abs * 1000.0;
            let (p, p10) = select_si_prefix(scaled_g);
            return (format!("{p}g"), Scale::pow10(p10 - 3));
        } else {
            return ("kg".into(), Scale::ONE);
        }
    } else if dim == DimExp::CURRENT {
        Some(("A", true))
    } else if dim == DimExp::TEMP {
        Some(("K", false))
    } else if dim == DimExp::AMOUNT {
        Some(("mol", true))
    } else if dim == DimExp::LUMINOUS {
        Some(("cd", false))
    } else if dim == DimExp::energy() {
        Some(("J", true))
    } else if dim == DimExp::power() {
        Some(("W", true))
    } else if dim == DimExp::force() {
        Some(("N", true))
    } else if dim == DimExp::pressure() {
        Some(("Pa", true))
    } else if dim == DimExp::frequency() {
        Some(("Hz", true))
    } else if dim == DimExp::voltage() {
        Some(("V", true))
    } else if dim == DimExp::charge() {
        Some(("C", true))
    } else if dim == DimExp::capacitance() {
        Some(("F", true))
    } else if dim == DimExp::resistance() {
        Some(("Ω", true))
    } else if dim == DimExp::mag_flux_density() {
        Some(("T", true))
    } else if dim == DimExp::inductance() {
        Some(("H", true))
    } else if dim == DimExp::DATA {
        // Prefer B / KiB / MiB / GiB cleanly when >= 8 bits
        if abs >= 8.0 {
            let bytes = abs / 8.0;
            let (prefix, p2) = if bytes >= 1024.0 * 1024.0 * 1024.0 {
                ("Gi", 30)
            } else if bytes >= 1024.0 * 1024.0 {
                ("Mi", 20)
            } else if bytes >= 1024.0 {
                ("Ki", 10)
            } else {
                ("", 0)
            };
            return (
                format!("{prefix}B"),
                Scale {
                    coeff: Rat::from_frac(8, 1).unwrap(),
                    pow10: 0,
                    pow2: p2,
                    pi_pow: 0,
                },
            );
        } else {
            return ("bit".into(), Scale::ONE);
        }
    } else {
        None
    };

    if let Some((base, allow_prefix)) = si_unit {
        if allow_prefix {
            let (prefix, p10) = select_si_prefix(abs);
            return (format!("{prefix}{base}"), Scale::pow10(p10));
        }
        return (base.into(), Scale::ONE);
    }

    (format_compound_dim_unit(dim, ""), Scale::ONE)
}

fn select_si_prefix(abs: f64) -> (&'static str, i32) {
    if abs >= 1e9 {
        ("G", 9)
    } else if abs >= 1e6 {
        ("M", 6)
    } else if abs >= 1e3 {
        ("k", 3)
    } else if abs >= 1.0 {
        ("", 0)
    } else if abs >= 1e-3 {
        ("m", -3)
    } else if abs >= 1e-6 {
        ("µ", -6)
    } else if abs >= 1e-9 {
        ("n", -9)
    } else {
        ("p", -12)
    }
}

fn format_compound_dim_unit(dim: DimExp, prefix: &str) -> String {
    let base_syms = ["m", "kg", "s", "A", "K", "mol", "cd", "bit"];
    let mut num = Vec::new();
    let mut den = Vec::new();
    for (exp, sym) in dim.0.iter().zip(base_syms) {
        if exp.num == 0 {
            continue;
        }
        let base = format!("{prefix}{sym}");
        let power = exp.num.unsigned_abs();
        let term = match (power, exp.den) {
            (1, 1) => base,
            (_, 1) => format!("{base}^{power}"),
            (_, d) => format!("{base}^({power}/{d})"),
        };
        if exp.num > 0 {
            num.push(term);
        } else {
            den.push(term);
        }
    }
    let lhs = if num.is_empty() {
        "1".into()
    } else {
        num.join("*")
    };
    if den.is_empty() {
        lhs
    } else if den.len() == 1 {
        format!("{lhs}/{}", den[0])
    } else {
        format!("{lhs}/({})", den.join("*"))
    }
}

fn format_unit_latex(sym: &str) -> String {
    let mut tex = String::new();
    let mut chars = sym.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '°' => tex.push_str(r"{}^{\circ}"),
            'µ' | 'μ' => tex.push_str(r"\mu "),
            'Ω' => tex.push_str(r"\Omega "),
            '%' => tex.push_str(r"\%"),
            '_' => tex.push_str(r"\_"),
            '*' | '·' => tex.push_str(r"\cdot "),
            '^' => {
                let end = at + unit_power_end(&sym[at..]).unwrap_or(1);
                let raw = sym[at + 1..end].trim();
                let power = raw
                    .strip_prefix('(')
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(raw);
                tex.push_str("^{");
                tex.push_str(power);
                tex.push('}');
                while chars.next_if(|(i, _)| *i < end).is_some() {}
            }
            c if c.is_alphabetic() => {
                tex.push_str(r"\mathrm{");
                tex.push(c);
                while let Some((_, ch)) =
                    chars.next_if(|(_, c)| c.is_alphabetic() && !matches!(c, 'µ' | 'μ' | 'Ω'))
                {
                    tex.push(ch);
                }
                tex.push('}');
            }
            _ => tex.push(c),
        }
    }
    tex
}

pub(super) fn format_rat(r: Rat) -> String {
    if r.den == 1 {
        r.num.to_string()
    } else {
        format!("{}/{}", r.num, r.den)
    }
}

pub(super) fn format_rat_latex(r: Rat) -> String {
    if r.den == 1 {
        r.num.to_string()
    } else if r.num < 0 {
        format!(r"-\frac{{{}}}{{{}}}", r.num.unsigned_abs(), r.den)
    } else {
        format!(r"\frac{{{}}}{{{}}}", r.num, r.den)
    }
}

/// Extract exact rational tokens from a dimensionless engine solution output (`{{x -> -1/280}, {x -> 1/280}}`,
/// `list[-1/280,1/280]`, `[\nx == (-1/280),\nx == (1/280)\n]`).
pub(super) fn extract_solve_rationals(plain: &str, var: &str) -> Option<Vec<Rat>> {
    let inner = plain
        .trim()
        .strip_prefix("list[")
        .and_then(|s| s.strip_suffix(']'))
        .or_else(|| {
            plain
                .trim()
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
        })
        .or_else(|| {
            plain
                .trim()
                .strip_prefix("{{")
                .and_then(|s| s.strip_suffix("}}"))
        })?;
    let mut out = Vec::new();
    for field in inner.split(',') {
        let mut s = field.trim().trim_matches(['{', '}', '\n', ' ']).trim();
        if let Some((lhs, rhs)) = s.split_once("->").or_else(|| s.split_once("==")) {
            if lhs.trim() != var {
                return None;
            }
            s = rhs.trim();
        }
        out.push(Rat::parse_decimal_or_frac(s)?);
    }
    (!out.is_empty()).then_some(out)
}

/// Keep a single checked rational root in base units before the display
/// conversion. A tape reference must never rerun an unfiltered equation.
pub(super) fn solution_reference(
    answer: &Answer,
    variable: &str,
    output: Option<&UnitOutput>,
) -> Option<String> {
    if answer.check != super::check::Check::Passed {
        return None;
    }
    let roots = extract_solve_rationals(&answer.plain, variable)?;
    let [root] = roots.as_slice() else {
        return None;
    };
    let magnitude = format_rat(*root);
    match output {
        Some(o) if !o.quantity_dim.is_dimensionless() => {
            let units = format_compound_dim_unit(o.quantity_dim, "unit__");
            Some(format!("(({magnitude})*({units}))"))
        }
        _ => Some(magnitude),
    }
}

fn expanded_unit_name(u: &UnitDef) -> &str {
    match u.symbol.as_str() {
        "J" => "Joule",
        "W" => "Watt",
        "N" => "Newton",
        "V" => "Volt",
        "A" => "Ampere",
        "C" => "Coulomb",
        "F" => "Farad",
        "H" => "Henry",
        "K" => "Kelvin",
        "S" => "Siemens",
        "T" => "Tesla",
        "Pa" => "Pascal",
        "Hz" => "Hertz",
        "Wb" => "Weber",
        "Bq" => "Becquerel",
        "Gy" => "Gray",
        "Sv" => "Sievert",
        _ => &u.full_name,
    }
}

pub fn format_expanded_expr(
    expr: &Expr,
    target_clause: Option<&str>,
    scope: &Scope,
    unit_ctx: bool,
) -> (String, Vec<String>) {
    let mut resolved_units: Vec<String> = Vec::new();
    let mut unknowns: Vec<String> = Vec::new();
    let mut shadowed: Vec<String> = Vec::new();

    fn push_unique(list: &mut Vec<String>, item: String) {
        if !list.iter().any(|existing| existing == &item) {
            list.push(item);
        }
    }

    fn fmt_node(
        e: &Expr,
        top_level: bool,
        scope: &Scope,
        unit_ctx: bool,
        resolved_units: &mut Vec<String>,
        unknowns: &mut Vec<String>,
        shadowed: &mut Vec<String>,
    ) -> String {
        if e.1.is_empty() {
            if let Some(id) = e.0.strip_prefix("__casette_tape_refs[") {
                return format!("#{}", id.trim_end_matches(']'));
            }
            if scope.vars.contains_key(&e.0) {
                if let Some(u) = lookup_unit(&e.0, true) {
                    push_unique(
                        shadowed,
                        format!(
                            "{}: bound variable (shadows {})",
                            e.0,
                            expanded_unit_name(&u)
                        ),
                    );
                } else if let Some(pc) = CODATA_CONSTANTS.iter().find(|c| c.symbol == e.0) {
                    push_unique(
                        shadowed,
                        format!("{}: bound variable (shadows {})", e.0, pc.full_name),
                    );
                }
                return e.0.clone();
            }
            if decode_unit_marker(&e.0).is_none()
                && let Some(pc) = lookup_phys_const(&e.0, scope, unit_ctx)
            {
                push_unique(resolved_units, format!("{} ({})", pc.symbol, pc.full_name));
                return pc.full_name.to_owned();
            }
            if let Some(u) = resolve_atom_as_unit(&e.0, scope, unit_ctx) {
                let sym = decode_unit_marker(&e.0).unwrap_or(&u.symbol).to_owned();
                push_unique(resolved_units, sym);
                return expanded_unit_name(&u).to_owned();
            }
            if is_variable(&e.0) {
                push_unique(unknowns, e.0.clone());
            }
            return e.0.clone();
        }
        match (e.0.as_str(), e.1.as_slice()) {
            ("neg", [a]) => format!(
                "(-{})",
                fmt_node(
                    a,
                    false,
                    scope,
                    unit_ctx,
                    resolved_units,
                    unknowns,
                    shadowed
                )
            ),
            ("==", [a, b]) => {
                let lhs = fmt_node(
                    a,
                    false,
                    scope,
                    unit_ctx,
                    resolved_units,
                    unknowns,
                    shadowed,
                );
                let rhs = fmt_node(
                    b,
                    false,
                    scope,
                    unit_ctx,
                    resolved_units,
                    unknowns,
                    shadowed,
                );
                if top_level {
                    format!("{lhs} = {rhs}")
                } else {
                    format!("({lhs} = {rhs})")
                }
            }
            ("^", [a, b]) => {
                let lhs = fmt_node(
                    a,
                    false,
                    scope,
                    unit_ctx,
                    resolved_units,
                    unknowns,
                    shadowed,
                );
                let rhs = fmt_node(
                    b,
                    false,
                    scope,
                    unit_ctx,
                    resolved_units,
                    unknowns,
                    shadowed,
                );
                format!("({lhs}^{rhs})")
            }
            ("+" | "-" | "*" | "/" | "!=" | "<" | "<=" | ">" | ">=", [a, b]) => {
                let lhs = fmt_node(
                    a,
                    false,
                    scope,
                    unit_ctx,
                    resolved_units,
                    unknowns,
                    shadowed,
                );
                let rhs = fmt_node(
                    b,
                    false,
                    scope,
                    unit_ctx,
                    resolved_units,
                    unknowns,
                    shadowed,
                );
                format!("({lhs} {} {rhs})", e.0)
            }
            _ => {
                let args: Vec<String> =
                    e.1.iter()
                        .map(|c| {
                            fmt_node(
                                c,
                                false,
                                scope,
                                unit_ctx,
                                resolved_units,
                                unknowns,
                                shadowed,
                            )
                        })
                        .collect();
                format!("{}({})", e.0, args.join(", "))
            }
        }
    }

    let mut expanded = fmt_node(
        expr,
        true,
        scope,
        unit_ctx,
        &mut resolved_units,
        &mut unknowns,
        &mut shadowed,
    );
    if let Some(target) = target_clause {
        let trimmed = target.trim();
        let target_label = lookup_unit(trimmed, true)
            .map(|u| expanded_unit_name(&u).to_owned())
            .unwrap_or_else(|| trimmed.to_owned());
        expanded = format!("{expanded} to {target_label}");
    }

    let mut notes = Vec::new();
    if !resolved_units.is_empty() {
        notes.push(format!("Units: {}", resolved_units.join(", ")));
    }
    if !unknowns.is_empty() {
        let label = if unknowns.len() == 1 {
            "Unknown"
        } else {
            "Unknowns"
        };
        notes.push(format!("{label}: {}", unknowns.join(", ")));
    }
    notes.extend(shadowed);
    (expanded, notes)
}

pub fn format_unit_answer_with_modifier(
    answer: &mut Answer,
    output: &UnitOutput,
    modifier: Option<&super::modifiers::OutputModifier>,
) {
    use super::modifiers::OutputModifier;
    match modifier {
        Some(OutputModifier::UnitBase) => {
            if output.quantity_dim.is_dimensionless() {
                return;
            }
            let unit_sym = format_compound_dim_unit(output.quantity_dim, "");
            let unit_tex = format_unit_latex(&unit_sym);
            answer.plain = format!("{} {unit_sym}", answer.plain.trim());
            if let Some(l) = &mut answer.latex {
                *l = format!(r"{l}\,{unit_tex}");
            }
            if let Some(approx) = &mut answer.approximation {
                *approx = format!("{approx} {unit_sym}");
            }
        }
        Some(OutputModifier::UnitMixed) => {
            let si_val = answer
                .value
                .or_else(|| Rat::parse_decimal_or_frac(answer.plain.trim()).map(|r| r.to_f64()));
            if let Some(val) = si_val
                && let Some(mixed) = format_mixed_units(output.quantity_dim, val)
            {
                answer.plain = mixed.clone();
                answer.latex = Some(format!(r"\text{{{mixed}}}"));
                answer.approximation = None;
            } else {
                format_unit_answer(answer, output);
            }
        }
        Some(OutputModifier::UnitAutoPrefix(base_sym)) => {
            let si_val = answer
                .value
                .or_else(|| Rat::parse_decimal_or_frac(answer.plain.trim()).map(|r| r.to_f64()));
            if let Some(val) = si_val
                && let Some(base_def) = lookup_unit(base_sym, true)
                && base_def.dim == output.quantity_dim
            {
                let in_base = val / base_def.scale.to_f64();
                let (prefix, factor) = if base_def.dim == DimExp::DATA {
                    let abs = in_base.abs();
                    if abs >= 1024.0 * 1024.0 * 1024.0 {
                        ("Gi", 1024.0 * 1024.0 * 1024.0)
                    } else if abs >= 1024.0 * 1024.0 {
                        ("Mi", 1024.0 * 1024.0)
                    } else if abs >= 1024.0 {
                        ("Ki", 1024.0)
                    } else {
                        ("", 1.0)
                    }
                } else {
                    let (p, p10) = select_si_prefix(in_base.abs());
                    (p, 10f64.powi(p10))
                };
                let scaled = in_base / factor;
                let sym = format!("{prefix}{}", base_def.symbol);
                let unit_tex = format_unit_latex(&sym);
                let num_s = format_clean_float(scaled);
                answer.plain = format!("{num_s} {sym}");
                answer.latex = Some(format!(r"{num_s}\,{unit_tex}"));
                answer.value = Some(scaled);
                answer.approximation = None;
            } else {
                format_unit_answer(answer, output);
            }
        }
        Some(OutputModifier::UnitBinaryPrefix) => {
            if output.quantity_dim == DimExp::DATA
                && let Some(si_bits) = answer
                    .value
                    .or_else(|| Rat::parse_decimal_or_frac(answer.plain.trim()).map(|r| r.to_f64()))
            {
                let bytes = si_bits / 8.0;
                let abs = bytes.abs();
                let (prefix, factor) = if abs >= 1024.0_f64.powi(4) {
                    ("Ti", 1024.0_f64.powi(4))
                } else if abs >= 1024.0_f64.powi(3) {
                    ("Gi", 1024.0_f64.powi(3))
                } else if abs >= 1024.0_f64.powi(2) {
                    ("Mi", 1024.0_f64.powi(2))
                } else if abs >= 1024.0 {
                    ("Ki", 1024.0)
                } else {
                    ("", 1.0)
                };
                let scaled = bytes / factor;
                let sym = format!("{prefix}B");
                let num_s = format_clean_float(scaled);
                answer.plain = format!("{num_s} {sym}");
                answer.latex = Some(format!(r"{num_s}\,\text{{{sym}}}"));
                answer.value = Some(scaled);
                answer.approximation = None;
            } else {
                format_unit_answer(answer, output);
            }
        }
        Some(OutputModifier::UnitDecimalPrefix) => {
            if output.quantity_dim == DimExp::DATA
                && let Some(si_bits) = answer
                    .value
                    .or_else(|| Rat::parse_decimal_or_frac(answer.plain.trim()).map(|r| r.to_f64()))
            {
                let bytes = si_bits / 8.0;
                let abs = bytes.abs();
                let (prefix, factor) = if abs >= 1e12 {
                    ("T", 1e12)
                } else if abs >= 1e9 {
                    ("G", 1e9)
                } else if abs >= 1e6 {
                    ("M", 1e6)
                } else if abs >= 1e3 {
                    ("k", 1e3)
                } else {
                    ("", 1.0)
                };
                let scaled = bytes / factor;
                let sym = format!("{prefix}B");
                let num_s = format_clean_float(scaled);
                answer.plain = format!("{num_s} {sym}");
                answer.latex = Some(format!(r"{num_s}\,\text{{{sym}}}"));
                answer.value = Some(scaled);
                answer.approximation = None;
            } else if output.quantity_dim == DimExp::TIME {
                // Disambiguate `to d` on time quantities as days (86400 s) while keeping
                // `to d` on data sizes as decimal byte prefixes (`1024 B to d` -> `1.024 kB`).
                if let Some(var) = &output.solve_var {
                    format_solved_unit_answer(
                        answer,
                        var,
                        "d",
                        r"\text{d}",
                        Scale::from_frac(86400, 1),
                    );
                } else if let Some(si_sec) = answer
                    .value
                    .or_else(|| Rat::parse_decimal_or_frac(answer.plain.trim()).map(|r| r.to_f64()))
                {
                    let days = si_sec / 86400.0;
                    let num_s = format_clean_float(days);
                    answer.plain = format!("{num_s} d");
                    answer.latex = Some(format!(r"{num_s}\,\text{{d}}"));
                    answer.value = Some(days);
                    answer.approximation = None;
                }
            } else {
                format_unit_answer(answer, output);
            }
        }
        Some(OutputModifier::UnitOptimal | OutputModifier::Fraction | OutputModifier::Decimal)
        | None => format_unit_answer(answer, output),
        _ => {}
    }
}

fn format_clean_float(v: f64) -> String {
    if v != 0. && v.abs() < 1e-6 {
        return format!("{v:e}");
    }
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        return format!("{}", v.round() as i64);
    }
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn format_mixed_units(dim: DimExp, si_val: f64) -> Option<String> {
    if !si_val.is_finite() {
        return None;
    }
    let sign = if si_val < 0.0 { "-" } else { "" };
    let mut rem = si_val.abs();
    let ladder: &[(&str, f64)] = if dim == DimExp::TIME {
        &[("d", 86400.0), ("h", 3600.0), ("min", 60.0), ("s", 1.0)]
    } else if dim == DimExp::LENGTH {
        &[("mi", 1609.344), ("ft", 0.3048), ("in", 0.0254)]
    } else if dim == DimExp::MASS {
        &[("lb", 0.45359237), ("oz", 0.028349523125)]
    } else {
        return None;
    };
    let mut parts = Vec::new();
    for (idx, &(sym, unit_si)) in ladder.iter().enumerate() {
        let is_last = idx + 1 == ladder.len();
        if is_last {
            let v = rem / unit_si;
            if v > 1e-9 || parts.is_empty() {
                parts.push(format!("{} {sym}", format_clean_float(v)));
            }
        } else {
            let count = (rem / unit_si + 1e-9).floor();
            if count >= 1.0 {
                parts.push(format!("{} {sym}", count as i64));
                rem = (rem - count * unit_si).max(0.0);
            }
        }
    }
    Some(format!("{sign}{}", parts.join(" ")))
}

fn format_scaled_root_float(v: f64) -> String {
    if v.fract() == 0. && v.abs() < 1e15 {
        return format!("{}", v.round() as i64);
    }
    format!("{v}")
}

fn format_solved_unit_answer(
    answer: &mut Answer,
    var: &str,
    unit_sym: &str,
    unit_tex: &str,
    unit_scale: Scale,
) {
    let inv_factor = unit_scale.to_f64().recip();

    if let Some(si_rats) = extract_solve_rationals(&answer.plain, var)
        && let Some(unit_rat) = unit_scale.into_exact_rat()
    {
        let scaled_rats: Option<Vec<Rat>> = si_rats.iter().map(|r| r.div(unit_rat)).collect();
        if let Some(mut rats) = scaled_rats
            && rats.iter().all(|r| r.den <= 1_000_000)
        {
            // Sort deterministically so Woxi/Sage/Giac agree on order!
            rats.sort_by(|a, b| a.to_f64().total_cmp(&b.to_f64()));
            let plain_vals: Vec<String> = rats
                .iter()
                .map(|r| format!("{} {unit_sym}", format_rat(*r)))
                .collect();
            let latex_vals: Vec<String> = rats
                .iter()
                .map(|r| format!(r"{}\,{unit_tex}", format_rat_latex(*r)))
                .collect();
            let approx_vals: Vec<String> = rats
                .iter()
                .map(|r| format!("{} {unit_sym}", r.to_f64()))
                .collect();
            answer.plain = format!("{var} = {}", plain_vals.join(", "));
            answer.latex = Some(if rats.len() == 1 {
                format!("{var} = {}", latex_vals[0])
            } else {
                format!(r"{var} \in \left\{{{}\right\}}", latex_vals.join(r",\; "))
            });
            answer.approximation = Some(format!("{var} ∈ {{{}}}", approx_vals.join(", ")));
            let mut scaled_roots: Vec<f64> = rats.iter().map(|r| r.to_f64()).collect();
            scaled_roots.sort_by(f64::total_cmp);
            answer.value = (scaled_roots.len() == 1).then_some(scaled_roots[0]);
            answer.roots = Some(scaled_roots);
            return;
        }
    }

    // Fallback for irrational or decimal roots: scale `roots`, `plain`, `latex`, `value`, `approximation`.
    if let Some(mut roots) = answer.roots.clone()
        && !roots.is_empty()
    {
        for r in &mut roots {
            *r *= inv_factor;
        }
        roots.sort_by(f64::total_cmp);
        let formatted: Vec<String> = roots.iter().map(|&r| format_scaled_root_float(r)).collect();
        let plain_vals: Vec<String> = formatted
            .iter()
            .map(|s| format!("{s} {unit_sym}"))
            .collect();
        let latex_vals: Vec<String> = formatted
            .iter()
            .map(|s| format!(r"{s}\,{unit_tex}"))
            .collect();
        let approx_vals: Vec<String> = roots.iter().map(|r| format!("{r} {unit_sym}")).collect();
        answer.plain = format!("{var} = {}", plain_vals.join(", "));
        answer.latex = Some(if roots.len() == 1 {
            format!("{var} = {}", latex_vals[0])
        } else {
            format!(r"{var} \in \left\{{{}\right\}}", latex_vals.join(r",\; "))
        });
        answer.approximation = Some(format!("{var} ∈ {{{}}}", approx_vals.join(", ")));
        answer.value = (roots.len() == 1).then_some(roots[0]);
        answer.roots = Some(roots);
        return;
    }

    answer.plain = format!("{} {unit_sym}", answer.plain.trim());
    if let Some(l) = &mut answer.latex {
        *l = format!(r"{l}\,{unit_tex}");
    }
    if let Some(approx) = &mut answer.approximation {
        *approx = format!("{approx} {unit_sym}");
    }
}

/// Restore dimensions with exact rational scaling when available.
pub fn format_unit_answer(answer: &mut Answer, output: &UnitOutput) {
    match &output.target {
        TargetMode::Explicit {
            display,
            latex,
            scale,
            ..
        } => {
            if let Some(var) = &output.solve_var {
                format_solved_unit_answer(answer, var, display, latex, *scale);
                return;
            }
            if !display.is_empty() {
                let unit_tex = latex;
                answer.plain = format!("{} {display}", answer.plain.trim());
                if let Some(l) = &mut answer.latex {
                    *l = format!(r"{l}\,{unit_tex}");
                }
                if let Some(approx) = &mut answer.approximation {
                    *approx = format!("{approx} {display}");
                }
            }
        }
        TargetMode::Auto => {
            if output.quantity_dim.is_dimensionless() {
                return;
            }
            if let Some(var) = &output.solve_var {
                let rep_mag = answer
                    .roots
                    .as_deref()
                    .and_then(|rs| {
                        rs.iter()
                            .copied()
                            .filter(|v| v.is_finite() && *v != 0.0)
                            .map(f64::abs)
                            .next()
                    })
                    .unwrap_or(1.0);
                let (unit_sym, unit_scale) = choose_auto_unit(output.quantity_dim, rep_mag);
                let unit_tex = format_unit_latex(&unit_sym);
                format_solved_unit_answer(answer, var, &unit_sym, &unit_tex, unit_scale);
                return;
            }

            // Scalar quantity with auto-prefix
            let si_val = answer
                .value
                .or_else(|| Rat::parse_decimal_or_frac(answer.plain.trim()).map(|r| r.to_f64()));
            let (unit_sym, unit_scale) =
                choose_auto_unit(output.quantity_dim, si_val.map_or(1.0, f64::abs));
            if unit_sym.is_empty() {
                return;
            }
            let unit_tex = format_unit_latex(&unit_sym);
            let inv_factor = unit_scale.to_f64().recip();

            if let Some(si_rat) = Rat::parse_decimal_or_frac(answer.plain.trim())
                && let Some(unit_rat) = unit_scale.into_exact_rat()
                && let Some(scaled) = si_rat.div(unit_rat)
            {
                let v = scaled.to_f64();
                answer.plain = format!("{} {unit_sym}", format_rat(scaled));
                answer.latex = Some(format!(r"{}\,{unit_tex}", format_rat_latex(scaled)));
                answer.value = Some(v);
                answer.approximation = if scaled.den != 1 {
                    Some(format!("{v} {unit_sym}"))
                } else {
                    None
                };
                return;
            }

            if let Some(v) = si_val {
                let scaled_v = v * inv_factor;
                answer.value = Some(scaled_v);
                if unit_scale.is_one() {
                    answer.plain = format!("{} {unit_sym}", answer.plain.trim());
                    if let Some(l) = &mut answer.latex {
                        *l = format!(r"{l}\,{unit_tex}");
                    }
                    if let Some(approx) = &mut answer.approximation {
                        *approx = format!("{approx} {unit_sym}");
                    }
                } else {
                    answer.plain = format!("{scaled_v} {unit_sym}");
                    answer.latex = Some(format!(r"{scaled_v}\,{unit_tex}"));
                    answer.approximation = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static CUSTOM_UNIT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn worker_decimals_reduce_exactly_across_exponents_and_precision() {
        for text in [
            "1e-17",
            "1.00000000000000e-17",
            "0.10000000000000000E-16",
            "0.00000000000000001",
        ] {
            assert_eq!(
                Rat::parse_decimal_or_frac(text),
                Rat::from_frac(1, 100_000_000_000_000_000)
            );
        }
        assert_eq!(
            Rat::parse_decimal_or_frac("-1.25e+4"),
            Rat::from_frac(-12_500, 1)
        );
        assert_eq!(Rat::parse_decimal_or_frac(".0"), Some(Rat::ZERO));
        for text in [
            "1e-2147483648",
            "1e2147483647",
            "1e--3",
            ".",
            "-.",
            ".-3",
            "--5.0",
            "1.2.3",
        ] {
            assert!(Rat::parse_decimal_or_frac(text).is_none(), "{text}");
        }
    }

    #[test]
    fn unit_catalog_has_canonical_entries() {
        assert!(BUILTIN_UNITS.by_symbol.contains_key("m"));
    }

    #[test]
    fn unit_exponents_do_not_wrap_or_lose_dimensions() {
        let scope = Scope::default();
        for text in [
            "1/((1 m)^(-16384))^2",
            "(1 m)^32767 * 1 m + 1",
            "1 m^(1/300) * 1 m^(1/301)",
            "x^32767*x=1 m",
        ] {
            assert_eq!(
                scope.compile(text).err().as_deref(),
                Some(EXPONENT_RANGE),
                "{text}"
            );
            assert_eq!(
                scope.interpret_plain(text).error.as_deref(),
                Some(EXPONENT_RANGE),
                "{text}"
            );
        }
        // Subtracting two minimum exponents is valid even though negating
        // either of them in i16 would overflow.
        let ratio = scope
            .compile("(1 m^(-16384))^2 / (1 m^(-16384))^2")
            .unwrap();
        assert!(ratio.unit_output.unwrap().quantity_dim.is_dimensionless());
        assert_eq!(super::super::check::value(&ratio.expr, "", 0.), Some(1.));
    }

    #[test]
    fn equations_reuse_inferred_dimensions_and_only_exempt_exact_zero() {
        let scope = Scope::default();
        for text in [
            "x + 2 m = 0e-500",
            "x + 2*x = 15 m",
            "x + 1 m = x^2 / (1 m)",
            "nthroot(x,3) = 2 m^(1/3)",
        ] {
            let result = scope.compile(text).unwrap();
            assert_eq!(
                result.unit_output.unwrap().quantity_dim,
                DimExp::LENGTH,
                "{text}"
            );
        }
        for text in [
            "x + 2 m = 1e-500",
            "x + 2 m = 0 kg",
            "(x + 1 m)*(x + 1 s) = 1 m*s",
            "x*(1 m) = x*(2 s)",
            "(x + 1 m)^16384 * x^16384 = 2 m",
        ] {
            assert!(scope.compile(text).is_err(), "{text}");
            assert!(scope.interpret_plain(text).error.is_some(), "{text}");
        }
    }

    #[test]
    fn unit_formulas_check_scale_and_dimension_arithmetic() {
        let custom = HashMap::new();
        assert_eq!(
            parse_unit_formula("((((m^12)^12)^12)^12)^12", &custom)
                .err()
                .as_deref(),
            Some(EXPONENT_RANGE)
        );
        assert!(Scale::pow10(i32::MAX).mul(Scale::pow10(1)).is_none());
        assert!(Scale::pow2(i32::MIN).div(Scale::pow2(1)).is_none());
        assert!(
            Scale::pow10(i32::MAX)
                .mul(Scale::from_frac(10, 1))
                .is_none()
        );
        assert!(Scale::pow2(127).into_exact_rat().is_none());
        assert_eq!(
            Scale::pow2(i32::MIN).to_expr().source(),
            "(1/(2^2147483648))"
        );
        assert!(SmallRat::from_frac(i32::MIN, 1).is_none());
    }

    #[test]
    fn exact_scale_and_dim_algebra_preserve_rational_precision() {
        let _guard = CUSTOM_UNIT_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let pt = lookup_unit("pt", true).unwrap();
        let inch = lookup_unit("in", true).unwrap();
        let pts_per_in = inch.scale.div(pt.scale).unwrap().into_exact_rat().unwrap();
        assert_eq!(pts_per_in, Rat { num: 72, den: 1 });

        let kib = lookup_unit("KiB", true).unwrap();
        let b = lookup_unit("B", true).unwrap();
        assert_eq!(
            kib.scale.div(b.scale).unwrap().into_exact_rat().unwrap(),
            Rat { num: 1024, den: 1 }
        );
    }

    #[test]
    fn catalog_covers_typography_astro_cooking_log_temp_and_cgs() {
        let _guard = CUSTOM_UNIT_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for sym in [
            "m", "kg", "s", "A", "K", "mol", "cd", "J", "W", "N", "Pa", "Hz", "C", "V", "F", "ohm",
            "S", "Wb", "T", "H", "rad", "sr", "lm", "lx", "Bq", "Gy", "Sv", "kat", "pt", "tex_pt",
            "dd", "NewDidot", "pica", "cicero", "twip", "px", "degC", "degF", "degR", "dB", "dBm",
            "dBW", "dBV", "dBu", "Np", "bel", "mpg", "L/100km", "au", "ly", "pc", "M_sun", "R_sun",
            "M_earth", "nmi", "kn", "fathom", "cable", "league", "furlong", "chain", "rod", "mil",
            "Å", "barn", "acre", "ha", "tsp", "tbsp", "floz", "cup", "pint", "qt", "gal", "bbl",
            "gill", "peck", "bushel", "tonne", "Da", "ct", "gr", "oz", "ozt", "lb", "stone",
            "slug", "lbf", "kgf", "dyn", "bar", "mbar", "atm", "torr", "mmHg", "inHg", "psi",
            "ksi", "eV", "MeV", "Wh", "kWh", "cal", "kcal", "BTU", "erg", "hp", "P", "St", "Ah",
            "mAh", "G", "Oe", "Mx", "nit", "fc", "diopter", "Ci", "rem", "rad_dose", "R", "bit",
            "B", "KiB", "YiB", "bps", "percent", "‰", "ppm", "ppb", "deg", "arcmin", "arcsec",
            "grad", "turn",
        ] {
            assert!(lookup_unit(sym, true).is_some(), "missing unit '{sym}'");
        }
    }

    #[test]
    fn custom_units_preserve_the_builtin_catalog_across_json_roundtrip() {
        let dir = std::env::temp_dir().join(format!("lsc-units-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("calculator_units.json");
        let store = CustomUnitStore {
            units: vec![
                CustomUnitDef {
                    symbol: "smoot".into(),
                    name: "smoot".into(),
                    definition: "67 * in".into(),
                    allow_si_prefix: false,
                    allow_iec_prefix: false,
                },
                CustomUnitDef {
                    symbol: "pt".into(),
                    name: "custom pt".into(),
                    definition: "1 * m".into(),
                    allow_si_prefix: false,
                    allow_iec_prefix: false,
                },
            ],
        };
        let saved = CustomUnitStore::save_to_path(&path, None, &store).unwrap();
        let (_, loaded) = CustomUnitStore::load_from_path(&path).unwrap();
        assert_eq!(loaded.units.len(), 2);
        let _ = saved;
        assert!(builtin_conflict("pt").is_some());
        assert!(builtin_conflict("smoot").is_none());

        let warnings = {
            let _guard = CUSTOM_UNIT_TEST_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let warnings = set_custom_units(&loaded.units);
            assert_eq!(warnings.len(), 1);
            let smoot = lookup_unit("smoot", true).unwrap();
            assert_eq!(smoot.dim, DimExp::LENGTH);
            let mut conflicts = loaded.units.clone();
            for sym in ["m", "cm", "kW", "KiB"] {
                assert!(builtin_conflict(sym).is_some(), "{sym}");
                conflicts.push(CustomUnitDef {
                    symbol: sym.into(),
                    definition: "2 * ft".into(),
                    ..loaded.units[0].clone()
                });
            }
            let skipped = set_custom_units(&conflicts);
            assert_eq!(skipped.len(), 5, "{skipped:?}");
            assert_eq!(Scope::default().preview("1 m to cm"), Some(100.));
            assert_eq!(Scope::default().preview("1 km to m"), Some(1000.));
            set_custom_units(&[]);
            warnings
        };
        assert_eq!(warnings.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edits_preserve_custom_unit_dependencies_and_reject_invalid_replacements() {
        let unit = |name: &str, definition: &str| CustomUnitDef {
            symbol: name.into(),
            name: name.into(),
            definition: definition.into(),
            allow_si_prefix: true,
            allow_iec_prefix: false,
        };
        let mut store = CustomUnitStore::default();
        store.upsert(unit("stride", "2 * m")).unwrap();
        store.upsert(unit("course", "10 * stride")).unwrap();
        store.upsert(unit("stride", "3 * m")).unwrap();
        assert!(store.upsert(unit("stride", "2 * course")).is_err());
        assert!(store.upsert(unit("cm", "3 * m")).is_err());
        let (units, errors) = custom_catalog(&store.units);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(units["course"].scale.to_f64(), 30.);
        assert_eq!(store.units.len(), 2);
    }

    #[test]
    fn rational_quantities_and_parameters_keep_their_meaning() {
        let mut scope = Scope::default();
        for (text, expected) in [
            ("25/7 ms to s", 1. / 280.),
            ("25 / 7 ms to s", 1. / 280.),
            ("1/2 kg to g", 500.),
            ("-1/2 m to cm", -50.),
            ("10 m / 2 s to m/s", 5.),
            ("3 m ^ 2 to cm^2", 30_000.),
            ("2 m^(2) to cm^2", 20_000.),
            ("2 m^(-2) * 3 m^2", 6.),
            ("2 m*s^(-1) to m/s", 2.),
            ("2 m^(-1/2) * 3 m^0.5", 6.),
            ("2 1/m^(1/2) * 3 m^(1/2)", 6.),
            ("2 1/(m*s) * 3 m*s", 6.),
            ("3 1/s to Hz", 3.),
            ("(10 L/100km)/2 to mpg", 112_903. / 2_400.),
            ("(3 m)^2 to cm^2", 90_000.),
            ("1/2 * 9.81 m/s^2 * (2 s)^2 to m", 19.62),
        ] {
            let value = scope.preview(text).unwrap_or_else(|| panic!("{text}"));
            assert!((value - expected).abs() < 1e-12, "{text}: {value}");
        }
        let (name, def) = scope.compile("d(t)=3 m/s*t").unwrap().func_binding.unwrap();
        scope.funcs.insert(name, def);
        assert_eq!(scope.preview("d(10 s) to m"), Some(30.));
        assert_eq!(scope.preview("d(20 s) to m"), Some(60.));
        assert_eq!(scope.preview("3 m/s*t where t=20 s to m"), Some(60.));
        assert_eq!(format_unit_latex("cm^2"), r"\mathrm{cm}^{2}");
        assert_eq!(format_unit_latex("m^(1/2)"), r"\mathrm{m}^{1/2}");
        assert_eq!(format_unit_latex("1/m^(-2)"), r"1/\mathrm{m}^{-2}");
        assert_eq!(format_unit_latex("°F"), r"{}^{\circ}\mathrm{F}");
    }

    #[test]
    fn compound_units_round_trip_with_their_original_dimensions() {
        let scope = Scope::default();
        let half = SmallRat::from_frac(1, 2).unwrap();
        for dim in [
            DimExp::LENGTH.scale(half),
            DimExp::LENGTH.scale(half).scale(SmallRat::from_int(-1)),
            DimExp::DIMENSIONLESS.sub(DimExp::LENGTH.add(DimExp::TIME)),
            DimExp::TIME.sub(DimExp::LENGTH),
        ] {
            let text = format!("2 {}", format_compound_dim_unit(dim, ""));
            let output = scope.compile(&text).unwrap().unit_output.unwrap();
            assert_eq!(output.quantity_dim, dim, "{text}");
            assert_eq!(scope.preview(&text), Some(2.), "{text}");
        }
        assert_eq!(scope.preview("2 1/m*s to s/m"), Some(2.));
        assert!(scope.compile("2 1/2 kg").is_err());
    }

    #[test]
    fn dimensional_algebra_solves_flagship_rejects_mismatches_and_protects_algebra() {
        let mut scope = Scope::default();

        // Flagship equation: 10*J/(196x^2)=4*kW/s -> dim(x) = Time
        let flagship = scope.compile("10*J/(196x^2)=4*kW/s").unwrap();
        assert_eq!(flagship.expr.0, "solve");
        let unit_out = flagship.unit_output.unwrap();
        assert_eq!(unit_out.quantity_dim, DimExp::TIME);
        assert_eq!(unit_out.solve_var.as_deref(), Some("x"));

        // Dimension mismatches fail with descriptive dimension names
        let add_err = scope.compile("10*m + 5*s").err().unwrap();
        assert!(
            add_err.contains("length") && add_err.contains("time"),
            "{add_err}"
        );
        let eq_err = scope.compile("10*m = 5*s").err().unwrap();
        assert!(
            eq_err.contains("length") && eq_err.contains("time"),
            "{eq_err}"
        );
        let conv_err = scope.compile("5*kg to s").err().unwrap();
        assert!(
            conv_err.contains("mass") && conv_err.contains("time"),
            "{conv_err}"
        );

        // Ordinary algebra stays untouched when no unambiguous units exist
        let alg = scope.compile("m^2 + 2*m + 1 = 0").unwrap();
        assert!(alg.unit_output.is_none());
        assert_eq!(alg.expr.0, "solve");

        // User-bound variable shadows single-letter unit symbols (`A = 12` shadows Ampere)
        scope.vars.insert("A".into(), "12".into());
        let shadowed = scope.compile("A * 2").unwrap();
        assert!(shadowed.unit_output.is_none());
    }

    #[test]
    fn unit_stress_parsing_rejections_and_latex_targets() {
        let scope = Scope::default();

        // Compound spaced units and Planck constant disambiguation
        let kmh = scope.compile("100 km/h to m/s").unwrap();
        assert!(kmh.unit_output.is_some());
        assert!(kmh.lowered.contains("unit__km") || !kmh.expr.source().contains('h'));

        let planck = scope.compile("h * c / (532 nm) to eV").unwrap();
        assert_eq!(
            planck.unit_output.as_ref().unwrap().quantity_dim,
            DimExp::energy()
        );
        assert!(planck.expr.source().contains("6.626"));

        let paren_unit = scope.compile("(5 + 3) km to m").unwrap();
        assert_eq!(
            paren_unit.unit_output.as_ref().unwrap().quantity_dim,
            DimExp::LENGTH
        );

        // Unicode and LaTeX target formulas
        for target in [
            "µW/cm^2",
            "kΩ",
            "J/(mol*K)",
            "m/s^2",
            r"\text{m}/\text{s}",
            r"\text{kHz}",
        ] {
            assert!(
                is_unit_target_expression(target),
                "target '{target}' failed to parse"
            );
        }

        // Negative affine temp lowers to (-40) + 273.15 = 233.15 K (not -(40 + 273.15))
        let neg_c = scope.compile("-40 degC to degF").unwrap();
        let src = neg_c.expr.source();
        assert!(
            src.contains("(-40)") || src.contains("neg(40)"),
            "expected negation pushed onto -40 in {src}"
        );

        // Additive/subtractive/radical dimensional inference in equations
        let eq_lin = scope.compile("2*x + 5 m = 15 m").unwrap();
        assert_eq!(
            eq_lin.unit_output.as_ref().unwrap().quantity_dim,
            DimExp::LENGTH
        );

        let eq_quad = scope
            .compile("x^2 + 3 m * x - 10 m^2 = 0 where x > 0")
            .unwrap();
        assert_eq!(
            eq_quad.unit_output.as_ref().unwrap().quantity_dim,
            DimExp::LENGTH
        );

        // Note: uppercase `L` is liter (volume), so use `x` for unknown pendulum length.
        let eq_pend = scope.compile("2*pi*sqrt(x / g_0) = 2 s").unwrap();
        assert_eq!(
            eq_pend.unit_output.as_ref().unwrap().quantity_dim,
            DimExp::LENGTH
        );

        let eq_target = scope
            .compile("10*J/(196x^2) = 4*kW/s where x > 0 to us")
            .unwrap();
        let uo = eq_target.unit_output.unwrap();
        assert_eq!(uo.quantity_dim, DimExp::TIME);
        assert!(matches!(uo.target, TargetMode::Explicit { ref display, .. } if display == "us"));

        // Dimensional mismatches must fail cleanly
        for bad in [
            "5 m + 3 s",
            "10 J to W",
            "100 degC + 20 degC",
            "10 kg + 5 N",
            "sqrt(5 m) + 2 m",
            "sin(5 m)",
            "2*x + 5 m = 10 s",
            "10*J/(196x^2) = 4*kW/s to kg",
        ] {
            assert!(
                scope.compile(bad).is_err(),
                "expected dimensional error for '{bad}'"
            );
        }

        // Irrational solve fallback must scale plain/latex/value/roots consistently (not leave unscaled SI)
        let mut ans = Answer::default();
        ans.plain = "list[0.005]".into();
        ans.roots = Some(vec![0.005]);
        let out = UnitOutput {
            quantity_dim: DimExp::TIME,
            solve_var: Some("x".into()),
            target: TargetMode::Auto,
            warning: None,
        };
        format_unit_answer(&mut ans, &out);
        assert!(ans.plain.contains("5 ms"), "{}", ans.plain);
        assert_eq!(ans.value, Some(5.0));

        // Non-rational root fallback (e.g. engine returns symbolic/decimal string with roots in SI)
        let mut irr = Answer::default();
        irr.plain = "x == 0.007071067811865475".into();
        irr.roots = Some(vec![0.007071067811865475]);
        format_unit_answer(&mut irr, &out);
        assert!(
            irr.plain.contains("7.0710678") && irr.plain.contains("ms"),
            "irrational fallback failed to scale plain: '{}'",
            irr.plain
        );
        assert!((irr.value.unwrap() - 7.071067811865475).abs() < 1e-6);
    }

    #[test]
    fn affine_temperature_rules_enforce_add_reject_valid_ops_and_warn_on_kelvin_roundtrip() {
        let scope = Scope::default();

        // Direct addition of absolute affine temperatures must fail (including in equations / bad averages)
        for bad in [
            "20 degC + 30 degC",
            "20 degC + 30 degF",
            "20 degC + 30 degC = x",
            "(20 degC + 30 degC) / 3",
            "20 degC + 30 degC + 10 K",
        ] {
            let err = scope
                .compile(bad)
                .err()
                .unwrap_or_else(|| panic!("expected error for '{bad}'"));
            assert!(
                err.contains("Cannot add two absolute temperatures"),
                "unexpected error for '{bad}': {err}"
            );
        }

        // Comparison dimension mismatch must fail cleanly
        let cmp_err = scope.compile("20 degC < 5 m").err().unwrap();
        assert!(
            cmp_err.contains("temperature") && cmp_err.contains("length"),
            "{cmp_err}"
        );

        // Intervals, T + ΔT, averaging, extrema, and comparisons succeed with NO warning
        for ok in [
            "100 degC - 20 degC",
            "(100 degC - 20 degC) * 2",
            "(100 degC - 20 degC) / 10 s",
            "20 degC + 10 K",
            "20 degC - 10 K",
            "(20 degC + 30 degC) / 2",
            "(20 degC + 30 degC + 40 degC) / 3",
            "0.5 * (20 degC) + 0.5 * (30 degC)",
            "mean(20 degC, 30 degC)",
            "avg(32 degF, 212 degF)",
            "median(10 degC, 30 degC, 20 degC)",
            "min(20 degC, 80 degF)",
            "max(20 degC, 80 degF)",
            "20 degC < 80 degF",
            "20 degC == 68 degF",
        ] {
            let inp = scope
                .compile(ok)
                .unwrap_or_else(|e| panic!("failed to compile '{ok}': {e}"));
            let warn = inp.unit_output.as_ref().and_then(|u| u.warning.as_deref());
            assert!(warn.is_none(), "unexpected warning for '{ok}': {warn:?}");
        }

        // Interval subtraction stays in linear Kelvin (NOT auto-converted back to °C)
        let diff = scope.compile("100 degC - 20 degC").unwrap();
        assert!(matches!(
            diff.unit_output.as_ref().unwrap().target,
            TargetMode::Auto
        ));

        // Questionable operations auto-convert through Kelvin and attach the exact warning
        for warned in [
            "20 degC * 2",
            "68 degF * 2",
            "20 degC / 2",
            "20 degC * 2 to K",
            "100 degC / 20 degC",
            "(20 degC)^2",
            "k_B * 20 degC",
            "10 K - 20 degC",
            "20 degC * x = 586.3 K",
        ] {
            let inp = scope
                .compile(warned)
                .unwrap_or_else(|e| panic!("failed to compile '{warned}': {e}"));
            let warn = inp.unit_output.as_ref().and_then(|u| u.warning.as_deref());
            assert_eq!(
                warn,
                Some(AFFINE_TEMP_KELVIN_WARNING),
                "expected Kelvin roundtrip warning for '{warned}'"
            );
        }

        // Live plain preview propagates the warning without treating it as an error
        let preview = scope.interpret_plain("20 degC * 2");
        assert!(preview.error.is_none(), "{:?}", preview.error);
        assert_eq!(preview.warning.as_deref(), Some(AFFINE_TEMP_KELVIN_WARNING));
    }
}
