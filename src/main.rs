//! CLI for quantstats-rs — generate an HTML tear sheet from a returns CSV.
//!
//! This is a thin wrapper over the library's `html()` entry point so skills and
//! shell scripts can produce a tear sheet without writing Rust. It intentionally
//! pulls in no extra dependencies (only `chrono`, already required by the lib):
//! argument and CSV parsing are hand-rolled to keep the crate minimal.
//!
//! Usage:
//!   quantstats-rs report --returns RETURNS.csv [--benchmark BENCH.csv]
//!       [--output tearsheet.html] [--title TITLE] [--strategy-title NAME]
//!       [--benchmark-title NAME] [--rf 0.0] [--periods 252]
//!
//! CSV format: two columns `date,return` where `date` is `YYYY-MM-DD` and
//! `return` is the period (e.g. daily) return as a decimal fraction
//! (`0.01` == +1%). A leading header row is auto-detected and skipped, as are
//! blank lines and `#` comments.

use std::process::ExitCode;

use chrono::NaiveDate;
use quantstats_rs::{HtmlReportOptions, ReturnSeries, html};

fn main() -> ExitCode {
    match run() {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("quantstats-rs: error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let mut args = std::env::args().skip(1);

    let subcommand = match args.next() {
        Some(value) => value,
        None => return Err(format!("no subcommand given.\n\n{}", usage())),
    };

    match subcommand.as_str() {
        "-h" | "--help" | "help" => Ok(usage()),
        "report" => run_report(args),
        other => Err(format!("unknown subcommand '{other}'.\n\n{}", usage())),
    }
}

fn run_report(mut args: impl Iterator<Item = String>) -> Result<String, String> {
    let mut returns_path: Option<String> = None;
    let mut benchmark_path: Option<String> = None;
    let mut output = String::from("tearsheet.html");
    let mut title: Option<String> = None;
    let mut strategy_title = String::from("Strategy");
    let mut benchmark_title: Option<String> = None;
    let mut risk_free_rate = 0.0_f64;
    let mut periods_per_year = 252_u32;

    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--returns" => returns_path = Some(take_value(&mut args, &flag)?),
            "--benchmark" => benchmark_path = Some(take_value(&mut args, &flag)?),
            "--output" | "-o" => output = take_value(&mut args, &flag)?,
            "--title" => title = Some(take_value(&mut args, &flag)?),
            "--strategy-title" => strategy_title = take_value(&mut args, &flag)?,
            "--benchmark-title" => benchmark_title = Some(take_value(&mut args, &flag)?),
            "--rf" => {
                let raw = take_value(&mut args, &flag)?;
                risk_free_rate = raw
                    .parse()
                    .map_err(|_| format!("--rf expects a number, got '{raw}'"))?;
            }
            "--periods" => {
                let raw = take_value(&mut args, &flag)?;
                periods_per_year = raw
                    .parse()
                    .map_err(|_| format!("--periods expects an integer, got '{raw}'"))?;
            }
            "-h" | "--help" => return Ok(usage()),
            other => return Err(format!("unknown flag '{other}'.\n\n{}", usage())),
        }
    }

    let returns_path = returns_path.ok_or("missing required --returns <csv>")?;
    let strategy = load_series(&returns_path, Some(strategy_title.clone()))?;

    // `benchmark` must outlive `options` because `with_benchmark` borrows it.
    let benchmark = match &benchmark_path {
        Some(path) => {
            let name = benchmark_title.clone().unwrap_or_else(|| "Benchmark".to_string());
            Some(load_series(path, Some(name))?)
        }
        None => None,
    };

    let mut options = HtmlReportOptions::default()
        .with_output(&output)
        .with_strategy_title(strategy_title);
    options.rf = risk_free_rate;
    options.periods_per_year = periods_per_year;
    if let Some(title) = title {
        options = options.with_title(title);
    }
    if let Some(benchmark_title) = benchmark_title {
        options = options.with_benchmark_title(benchmark_title);
    }
    if let Some(benchmark) = benchmark.as_ref() {
        options = options.with_benchmark(benchmark);
    }

    let report = html(&strategy, options).map_err(|error| error.to_string())?;

    let benchmark_note = benchmark_path
        .map(|path| format!(" vs benchmark {path}"))
        .unwrap_or_default();
    Ok(format!(
        "wrote {output} ({} bytes) from {returns_path}{benchmark_note}",
        report.len()
    ))
}

/// Pull the value that follows a flag, erroring if it is missing.
fn take_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("flag '{flag}' requires a value"))
}

/// Read a `date,return` CSV into a `ReturnSeries`, skipping a header row,
/// blank lines, and `#` comments.
fn load_series(path: &str, name: Option<String>) -> Result<ReturnSeries, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("cannot read {path}: {error}"))?;

    let mut dates: Vec<NaiveDate> = Vec::new();
    let mut values: Vec<f64> = Vec::new();

    for (zero_based, raw_line) in text.lines().enumerate() {
        let line_number = zero_based + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let mut columns = line.split(',');
        let date_field = columns.next().unwrap_or("").trim();
        let value_field = columns
            .next()
            .ok_or_else(|| format!("{path}:{line_number}: expected two columns 'date,return'"))?
            .trim();

        let date = match NaiveDate::parse_from_str(date_field, "%Y-%m-%d") {
            Ok(date) => date,
            // A first-line parse failure is treated as a header row and skipped;
            // anywhere else it is a real error.
            Err(_) if zero_based == 0 => continue,
            Err(_) => {
                return Err(format!(
                    "{path}:{line_number}: bad date '{date_field}' (want YYYY-MM-DD)"
                ));
            }
        };

        let value: f64 = match value_field.parse() {
            Ok(value) => value,
            Err(_) if zero_based == 0 => continue,
            Err(_) => {
                return Err(format!(
                    "{path}:{line_number}: bad return '{value_field}' (want a decimal fraction)"
                ));
            }
        };

        dates.push(date);
        values.push(value);
    }

    if dates.is_empty() {
        return Err(format!("{path}: no data rows parsed"));
    }

    ReturnSeries::new(dates, values, name).map_err(|error| error.to_string())
}

fn usage() -> String {
    let exe = "quantstats-rs";
    format!(
        "{exe} — QuantStats-style HTML tear sheets (Rust)\n\
         \n\
         USAGE:\n    \
         {exe} report --returns <csv> [options]\n\
         \n\
         REQUIRED:\n    \
         --returns <csv>          CSV of `date,return` rows (YYYY-MM-DD, decimal fraction)\n\
         \n\
         OPTIONS:\n    \
         --benchmark <csv>        Benchmark returns CSV (same format) for a vs-benchmark sheet\n    \
         -o, --output <html>      Output HTML path (default: tearsheet.html)\n    \
         --title <text>           Report title (default: \"Strategy Tearsheet\")\n    \
         --strategy-title <text>  Strategy column label (default: \"Strategy\")\n    \
         --benchmark-title <text> Benchmark column label (default: \"Benchmark\")\n    \
         --rf <float>             Annual risk-free rate as a fraction (default: 0.0)\n    \
         --periods <int>          Periods per year for annualization (default: 252)\n    \
         -h, --help               Show this help\n"
    )
}
