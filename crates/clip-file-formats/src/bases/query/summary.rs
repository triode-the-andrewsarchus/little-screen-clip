use super::*;

/// View entries assign a name to a column. The base's top-level summaries
/// supply optional expressions evaluated with the final column as 'values'.
pub(super) fn calculate(
    engine: &Engine<'_>,
    method: &str,
    values: Vec<V>,
) -> Result<String, String> {
    let text = if let Some(expr) = engine.summaries.get(method) {
        let values = V::list(values);
        values.cost()?;
        Eval::new(engine, None, Some(values))
            .run(expr.as_ref().map_err(Clone::clone)?)?
            .cell()
    } else {
        let v = builtin(method, &values)?;
        match (method, &v) {
            ("Average", V::Num(x)) => format!("{x:.2}"),
            _ => v.cell(),
        }
    };
    Ok(format!("{method} · {text}"))
}

fn builtin(method: &str, values: &[V]) -> Result<V, String> {
    let count = |f: fn(&V) -> bool| V::Num(values.iter().filter(|v| f(v)).count() as f64);
    Ok(match method {
        "Checked" => count(|v| matches!(v, V::Bool(true))),
        "Unchecked" => count(|v| matches!(v, V::Bool(false))),
        "Filled" => count(|v| !v.empty()),
        "Empty" => count(V::empty),
        "Unique" => V::Num(functions::unique(values).len() as f64),
        "Earliest" | "Latest" => date(method, values),
        "Range" if values.iter().any(|v| matches!(v, V::Date(_))) => date(method, values),
        "Average" => numeric("mean", values)?,
        "Range" | "Min" | "Max" | "Sum" | "Median" | "Stddev" => {
            numeric(&method.to_lowercase(), values)?
        }
        _ => return Err(format!("Unknown summary {method}")),
    })
}

fn date(method: &str, values: &[V]) -> V {
    let dates = values
        .iter()
        .filter_map(|v| if let V::Date(d) = v { Some(*d) } else { None });
    let Some(first) = dates.clone().min() else {
        return V::Null;
    };
    let last = dates.max().unwrap_or(first);
    match method {
        "Earliest" => V::Date(first),
        "Latest" => V::Date(last),
        _ => V::Span(dates::Duration::from_millis(
            (last - first).num_milliseconds(),
        )),
    }
}

pub(super) fn numeric(method: &str, values: &[V]) -> Result<V, String> {
    let mut data: Vec<_> = values
        .iter()
        .filter_map(|v| if let V::Num(n) = v { Some(*n) } else { None })
        .collect();
    if data.is_empty() {
        return Ok(if method == "sum" { V::Num(0.) } else { V::Null });
    }
    let n = data.len();
    let sum = data.iter().sum::<f64>();
    let mean = sum / n as f64;
    let min = data.iter().copied().fold(f64::INFINITY, f64::min);
    let max = data.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    V::number(match method {
        "mean" => mean,
        "sum" => sum,
        "min" => min,
        "max" => max,
        "range" => max - min,
        "median" => {
            data.sort_by(f64::total_cmp);
            (data[n / 2] + data[(n - 1) / 2]) / 2.
        }
        "stddev" => (data.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64).sqrt(),
        _ => return Err(format!("Unknown numeric summary {method}")),
    })
}
