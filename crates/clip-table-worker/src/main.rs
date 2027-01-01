//! Read a bounded columnar page or scientific array slice in the same
//! isolated namespace as the specialist reader. Only /input is supplied.
#![forbid(unsafe_code)]

mod arrays;
mod page;
mod source;
#[cfg(test)]
mod tests;

use std::{fs::File, io, process::ExitCode};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WIDTH: usize = 32;
const HEIGHT: usize = 128;

fn write<T: serde::Serialize>(output: Option<T>) -> Result<ExitCode> {
    let Some(output) = output else {
        return Ok(ExitCode::from(3));
    };
    serde_json::to_writer(io::stdout().lock(), &output)?;
    Ok(ExitCode::SUCCESS)
}

fn run() -> Result<ExitCode> {
    let mut args = std::env::args().skip(1);
    let format = args.next().ok_or("Missing table format")?;
    let file = File::open("/input")?;
    if matches!(
        format.as_str(),
        "hdf" | "h5" | "hdf5" | "nc" | "nc4" | "mat"
    ) {
        return write(arrays::read(file, &format, &args.collect::<Vec<_>>())?);
    }
    let first = args.next().ok_or("Missing page")?;
    match (first.as_str(), args.next()) {
        ("catalog", None) => write(source::inventory(file, &format)?),
        (page, Some(column)) if args.next().is_none() => table_page(file, &format, page, &column),
        _ => Err("Invalid table request".into()),
    }
}

fn table_page(file: File, format: &str, first: &str, column: &str) -> Result<ExitCode> {
    let page = first.parse::<usize>()?;
    let column = column.parse::<usize>()?;
    if page > 100_000_000 || column > 1_000_000 {
        return Err("Invalid table window".into());
    }
    let skip = page.checked_mul(HEIGHT).ok_or("Page offset overflow")?;
    write(source::read(file, format, skip, column * WIDTH)?)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
