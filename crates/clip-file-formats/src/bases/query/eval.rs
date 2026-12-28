use super::*;
use std::cell::{Cell, RefCell};

#[derive(Default, Clone, Copy)]
struct Bindings<'a> {
    value: Option<&'a V>,
    index: usize,
    acc: Option<&'a V>,
}

pub(super) struct Eval<'a> {
    engine: &'a Engine<'a>,
    row: Option<usize>,
    values: Option<V>,
    cache: RefCell<BTreeMap<String, Result<V, String>>>,
    depth: Cell<usize>,
}

impl<'a> Eval<'a> {
    pub fn new(engine: &'a Engine<'a>, row: Option<usize>, values: Option<V>) -> Self {
        Self {
            engine,
            row,
            values,
            cache: RefCell::default(),
            depth: Cell::default(),
        }
    }
    pub fn run(&self, expr: &Expr) -> Result<V, String> {
        self.eval(expr, Bindings::default())
    }
    pub fn column(&self, key: &str) -> Result<V, String> {
        if let Some(key) = key.strip_prefix("formula.") {
            return self.formula(key);
        }
        if let Some(key) = key.strip_prefix("file.") {
            return self.file_field(self.row, key);
        }
        if let Some(key) = key
            .strip_prefix("note[\"")
            .and_then(|s| s.strip_suffix("\"]"))
        {
            return Ok(self.note(key));
        }
        Ok(self.note(key.strip_prefix("note.").unwrap_or(key)))
    }
    fn note(&self, name: &str) -> V {
        self.row
            .map(|id| self.engine.vault.prop(id, name))
            .unwrap_or_default()
    }
    fn file_field(&self, row: Option<usize>, name: &str) -> Result<V, String> {
        match row {
            Some(id) => self.engine.vault.field(id, name),
            None => Ok(V::Null),
        }
    }

    fn formula(&self, name: &str) -> Result<V, String> {
        if let Some(v) = self.cache.borrow().get(name) {
            return v.clone();
        }
        let expr = self
            .engine
            .formulas
            .get(name)
            .ok_or_else(|| format!("Unknown formula {name}"))?
            .as_ref()
            .map_err(Clone::clone)?;
        self.cache.borrow_mut().insert(
            name.into(),
            Err(format!("Circular formula reference to {name}")),
        );
        // Formulas do not inherit a caller's value/index/acc variables.
        let value = self.run(expr);
        self.cache.borrow_mut().insert(name.into(), value.clone());
        value
    }

    fn eval(&self, expr: &Expr, env: Bindings<'_>) -> Result<V, String> {
        let depth = self.depth.get();
        if depth >= 48 {
            return Err("Expression or formula chain too deep".into());
        }
        self.engine.charge(16)?;
        self.depth.set(depth + 1);
        let result = self.inner(expr, env);
        self.depth.set(depth);
        let value = result?;
        let size = value.cost()?;
        if size > MAX_VALUE {
            return Err("Expression result too large".into());
        }
        self.engine.charge(size)?;
        Ok(value)
    }

    fn inner(&self, expr: &Expr, env: Bindings<'_>) -> Result<V, String> {
        use Expr::*;
        Ok(match expr {
            Null => V::Null,
            Bool(b) => V::Bool(*b),
            Number(n) => V::number(*n)?,
            String(s) => V::text(s.as_str()),
            Regex(re, g) => V::Pattern(re.clone(), *g),
            Name(key) => self.name(key, env),
            Array(a) => V::list(self.arguments(a, env)?),
            Object(fields) => {
                let pairs = fields
                    .iter()
                    .map(|(k, e)| Ok((k.clone(), self.eval(e, env)?)));
                V::Obj(
                    pairs
                        .collect::<Result<BTreeMap<_, _>, std::string::String>>()?
                        .into(),
                )
            }
            Unary(op, e) => unary(*op, self.eval(e, env)?)?,
            Binary(op, l, r) => self.binary(op, l, r, env)?,
            Get(left, key) => self.get(left, key, env)?,
            Call(target, name, args) => self.call(target.as_deref(), name, args, env)?,
        })
    }

    fn name(&self, key: &str, env: Bindings<'_>) -> V {
        let vault = &self.engine.vault;
        match key {
            "file" => self.row.map(|i| vault.file(i)).unwrap_or_default(),
            "note" => self.row.map(|i| vault.properties(i)).unwrap_or_default(),
            "this" => vault.origin.map(|i| vault.file(i)).unwrap_or_default(),
            "index" if env.value.is_some() => V::Num(env.index as f64),
            "value" if env.value.is_some() => env.value.cloned().unwrap_or_default(),
            "acc" if env.acc.is_some() => env.acc.cloned().unwrap_or_default(),
            "values" if self.values.is_some() => self.values.clone().unwrap_or_default(),
            _ => self.note(key),
        }
    }

    fn get(&self, left: &Expr, key: &Expr, env: Bindings<'_>) -> Result<V, String> {
        let key = self.eval(key, env)?.string();
        if let Expr::Name(ns) = left {
            let vault = &self.engine.vault;
            match ns.as_str() {
                "formula" => return self.formula(&key),
                "file" => return self.file_field(self.row, &key),
                "note" => return Ok(self.note(&key)),
                "this" if key != "file" => {
                    let Some(id) = vault.origin else {
                        return Ok(V::Null);
                    };
                    return Ok(if key == "note" {
                        vault.properties(id)
                    } else {
                        vault.prop(id, &key)
                    });
                }
                _ => {}
            }
        }
        let value = self.eval(left, env)?;
        match value {
            V::File(i, _) => self.file_field(Some(i), &key),
            V::Obj(o) => Ok(o.get(&key).cloned().unwrap_or_default()),
            V::Date(d) => dates::field(d, &key)
                .map(V::Num)
                .ok_or_else(|| format!("Unknown date field {key}")),
            V::Span(s) => s
                .field(&key)
                .map(V::Num)
                .ok_or_else(|| format!("Unknown duration field {key}")),
            V::List(a) if key == "length" => Ok(V::Num(a.len() as f64)),
            V::List(a) => Ok(key
                .parse::<usize>()
                .ok()
                .and_then(|i| a.get(i).cloned())
                .unwrap_or_default()),
            V::Text(s) => Ok(string_field(&s, &key)),
            V::Url(l) => Ok(string_field(&l.target, &key)),
            V::Null => Ok(V::Null),
            _ => Err(format!("Cannot access {key} on {}", value.kind())),
        }
    }

    fn arguments(&self, args: &[Expr], env: Bindings<'_>) -> Result<Vec<V>, String> {
        args.iter().map(|arg| self.eval(arg, env)).collect()
    }
    fn binary(&self, op: &str, l: &Expr, r: &Expr, env: Bindings<'_>) -> Result<V, String> {
        let a = self.eval(l, env)?;
        match op {
            "&&" => Ok(V::Bool(a.truthy() && self.eval(r, env)?.truthy())),
            "||" => Ok(V::Bool(a.truthy() || self.eval(r, env)?.truthy())),
            _ => value::binary(a, op, self.eval(r, env)?),
        }
    }
    fn call(
        &self,
        target: Option<&Expr>,
        name: &str,
        args: &[Expr],
        env: Bindings<'_>,
    ) -> Result<V, String> {
        let Some(receiver) = target else {
            if name == "if" {
                let [test, yes, rest @ ..] = args else {
                    return Err("if() needs a test and a result".into());
                };
                if rest.len() > 1 {
                    return Err("if() expects two or three arguments".into());
                }
                return if self.eval(test, env)?.truthy() {
                    self.eval(yes, env)
                } else {
                    rest.first().map_or(Ok(V::Null), |no| self.eval(no, env))
                };
            }
            return functions::global(self.engine, self.row, name, &self.arguments(args, env)?);
        };
        let value = self.eval(receiver, env)?;
        if let V::List(items) = &value
            && matches!(name, "filter" | "map" | "reduce")
        {
            return self.transform(items, name, args, env);
        }
        functions::method(self.engine, &value, name, &self.arguments(args, env)?)
    }

    fn transform(
        &self,
        items: &[V],
        name: &str,
        args: &[Expr],
        env: Bindings<'_>,
    ) -> Result<V, String> {
        let (expr, mut acc) = match (name, args) {
            ("reduce", [expr, init]) => (expr, Some(self.eval(init, env)?)),
            ("filter" | "map", [expr]) => (expr, None),
            _ => return Err(format!("Invalid arguments to {name}()")),
        };
        let mut out = Vec::new();
        let mut cost = 0;
        for (index, value) in items.iter().enumerate() {
            let result = self.eval(
                expr,
                Bindings {
                    value: Some(value),
                    index,
                    acc: acc.as_ref().or(env.acc),
                },
            )?;
            match name {
                "reduce" => acc = Some(result),
                "filter" if result.truthy() => out.push(value.clone()),
                "map" => {
                    cost += result.cost()?;
                    if cost > MAX_VALUE {
                        return Err("Mapped list is too large".into());
                    }
                    out.push(result);
                }
                _ => {}
            }
        }
        Ok(acc.unwrap_or_else(|| V::list(out)))
    }
}
fn unary(op: char, v: V) -> Result<V, String> {
    match (op, v) {
        ('!', v) => Ok(V::Bool(!v.truthy())),
        ('-', V::Span(s)) => s
            .scale(-1.)
            .map(V::Span)
            .ok_or_else(|| "Duration out of range".into()),
        ('-', v) => V::number(-v.numeric()?),
        ('+', v) => V::number(v.numeric()?),
        _ => Err("Invalid unary operator".into()),
    }
}
fn string_field(s: &str, key: &str) -> V {
    if key == "length" {
        return V::Num(s.encode_utf16().count() as f64);
    }
    key.parse::<usize>()
        .ok()
        .and_then(|i| s.encode_utf16().nth(i))
        .map(|c| V::text(String::from_utf16_lossy(&[c])))
        .unwrap_or_default()
}
