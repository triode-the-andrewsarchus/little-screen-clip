//! Read a bounded columnar page inside the same isolated namespace as the
//! PyArrow fallback. The sole input is a read-only file mounted at /input.
#![forbid(unsafe_code)]

mod page;
mod source;
#[cfg(test)]
mod tests;

use std::{fs::File, io, process::ExitCode};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WIDTH: usize = 32;
const HEIGHT: usize = 128;

fn run() -> Result<ExitCode> {
    let mut args = std::env::args().skip(1);
    let format = args.next().ok_or("Missing table format")?;
    let page = args.next().ok_or("Missing page")?.parse::<usize>()?;
    let column = args
        .next()
        .ok_or("Missing column window")?
        .parse::<usize>()?;
    if args.next().is_some() || page > 100_000_000 || column > 1_000_000 {
        return Err("Invalid table window".into());
    }
    let file = File::open("/input")?;
    let skip = page.checked_mul(HEIGHT).ok_or("Page offset overflow")?;
    let Some(output) = source::read(file, &format, skip, column * WIDTH)? else {
        // Specialized types retain their existing PyArrow representation.
        return Ok(ExitCode::from(3));
    };
    serde_json::to_writer(io::stdout().lock(), &output)?;
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
