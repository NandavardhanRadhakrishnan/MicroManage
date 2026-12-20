//! Developer tool: parse every transcript under a projects directory and print
//! how many parsed, how many did not, and why. Never used by tests.
//!
//! cargo run -p micromanage-core --release --example scan -- <projects_dir>

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use micromanage_core::discovery::discover;
use micromanage_core::parse::{ParseOutcome, parse_many};

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("usage: scan <projects_dir>"));
    let started = Instant::now();
    let projects = discover(&dir).expect("read projects dir");
    let mut paths = Vec::new();
    for s in projects.iter().flat_map(|p| &p.sessions) {
        paths.push(s.transcript.clone());
        paths.extend(s.subagents.iter().map(|a| a.transcript.clone()));
    }
    let bytes: u64 = paths
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    let out = parse_many(&paths);
    let (mut ok, mut reasons, mut ignored) = (0, BTreeMap::new(), BTreeMap::new());
    for (_, r) in &out {
        match r {
            Ok(ParseOutcome::Parsed(t)) => {
                ok += 1;
                for (k, n) in &t.ignored_line_types {
                    *ignored.entry(k.clone()).or_insert(0) += n;
                }
            }
            Ok(ParseOutcome::Unparsed(u)) => {
                let key = format!(
                    "{} (version {})",
                    u.reason.split(" at ").next().unwrap_or(""),
                    u.version.as_deref().unwrap_or("?")
                );
                *reasons.entry(key).or_insert(0) += 1;
            }
            Err(e) => *reasons.entry(format!("io: {e}")).or_insert(0) += 1,
        }
    }
    println!(
        "{} files, {:.1} MB, {:.2} s",
        out.len(),
        bytes as f64 / 1e6,
        started.elapsed().as_secs_f64()
    );
    println!("parsed: {ok}");
    for (r, n) in reasons {
        println!("unparsed {n}: {r}");
    }
    for (t, n) in ignored {
        println!("ignored type {t}: {n}");
    }
}
