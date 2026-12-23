//! Developer check: load the lifetime of every agent in a real folder and
//! print totals only, never transcript text. Never used by tests.
//!
//! cargo run -p micromanage-core --release --example lifetime_check -- <projects_dir> <db_path>

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use micromanage_core::context::NotRecorded;
use micromanage_core::index::Index;
use micromanage_core::lifetime::{ItemKind, Reach, load};
use micromanage_core::references::Outcome;

/// Tool results of one range of sizes.
#[derive(Default)]
struct Results {
    nothing_new: u64,
    no_reference: u64,
    not_known: u64,
    referenced: u64,
    values: u64,
    values_referenced: u64,
}

impl Results {
    fn print(&self, name: &str) {
        let all = self.nothing_new + self.no_reference + self.not_known + self.referenced;
        let pct = |n: u64, of: u64| 100.0 * n as f64 / of.max(1) as f64;
        println!(
            "results, {name}: {all}, referenced {:.1}%, no reference {:.1}%, not known {:.1}%, nothing new {:.1}%, values referenced {} of {} ({:.1}%)",
            pct(self.referenced, all),
            pct(self.no_reference, all),
            pct(self.not_known, all),
            pct(self.nothing_new, all),
            self.values_referenced,
            self.values,
            pct(self.values_referenced, self.values),
        );
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let usage = "usage: lifetime_check <projects_dir> <db_path>";
    let projects = PathBuf::from(args.next().expect(usage));
    let db = PathBuf::from(args.next().expect(usage));
    let mut index = Index::open(&db).expect("open index");
    index
        .update(&projects, &AtomicBool::new(false), &|_| {})
        .expect("update");
    let sessions = index.sessions().expect("sessions");

    let (mut agents, mut failed_loads, mut steps, mut recorded) = (0, 0, 0u64, 0u64);
    let mut not_recorded: BTreeMap<&str, u64> = BTreeMap::new();
    // NoReference steps in agents that have at least one recorded step.
    let mut gaps_in_recorded_files = 0u64;
    let mut steps_in_recorded_files = 0u64;
    let mut reach: BTreeMap<&str, u64> = BTreeMap::new();
    let (mut cut, mut shape_changed) = (0u64, 0u64);
    let (mut items, mut left, mut left_without_compaction) = (0u64, 0u64, 0u64);
    let mut results: [Results; 3] = Default::default();
    let mut slowest = (Duration::ZERO, 0usize);
    let mut largest = (0u64, 0usize);
    let t = Instant::now();
    for s in sessions.iter().filter(|s| !s.is_unparsed()) {
        for a in 0..s.agents.len() {
            agents += 1;
            let start = Instant::now();
            let Ok(l) = load(s, a) else {
                failed_loads += 1;
                continue;
            };
            let took = start.elapsed();
            if took > slowest.0 {
                slowest = (took, l.steps.len());
            }
            steps += l.steps.len() as u64;
            let any = l.steps.iter().any(|s| s.context.is_ok());
            if any {
                steps_in_recorded_files += l.steps.len() as u64;
            }
            for step in &l.steps {
                match &step.context {
                    Ok(_) => recorded += 1,
                    Err(e) => {
                        let why = match e {
                            NotRecorded::NoReference => "no reference",
                            NotRecorded::NoRequest => "no request",
                            NotRecorded::NoMessage { .. } => "no message",
                            NotRecorded::NoShape => "no shape",
                            NotRecorded::UnknownFormat { .. } => "unknown format",
                        };
                        *not_recorded.entry(why).or_default() += 1;
                        if any && *e == NotRecorded::NoReference {
                            gaps_in_recorded_files += 1;
                        }
                    }
                }
                let kind = match step.cache.reach {
                    Reach::Nothing => "nothing",
                    Reach::Through { .. } => "through",
                    Reach::Unknown => "unknown",
                };
                *reach.entry(kind).or_default() += 1;
                cut += step.cache.cut as u64;
                shape_changed += step.cache.shape_changed as u64;
            }
            items += l.items.len() as u64;
            for i in &l.items {
                if matches!(i.kind, ItemKind::ToolResult { .. }) {
                    let size = match i.chars {
                        0..1_000 => 0,
                        1_000..=10_000 => 1,
                        _ => 2,
                    };
                    let r = &mut results[size];
                    match i.trace.outcome() {
                        Outcome::NothingNew => r.nothing_new += 1,
                        Outcome::NoReference => r.no_reference += 1,
                        Outcome::NotKnown => r.not_known += 1,
                        Outcome::Referenced { .. } => r.referenced += 1,
                    }
                    r.values += i.trace.values.len() as u64;
                    r.values_referenced += i.trace.referenced() as u64;
                }
                if let Some(s) = i.left {
                    left += 1;
                    if l.steps[s].compactions.is_empty() {
                        left_without_compaction += 1;
                    }
                }
            }
            let chars: u64 = l.items.iter().map(|i| i.chars).sum();
            if chars > largest.0 {
                largest = (chars, l.items.len());
            }
        }
    }
    let pct = |n: u64, of: u64| 100.0 * n as f64 / of.max(1) as f64;
    let rebuild_failures: u64 = not_recorded
        .iter()
        .filter(|(k, _)| **k != "no reference")
        .map(|(_, n)| n)
        .sum();
    let known = reach.get("through").unwrap_or(&0) + reach.get("nothing").unwrap_or(&0);
    println!("agents: {agents} ({failed_loads} failed to load)");
    println!("steps: {steps}, recorded {recorded}, not recorded {not_recorded:?}");
    println!("steps whose named request does not rebuild: {rebuild_failures}");
    println!(
        "steps with no recorded request, in files that have some: {gaps_in_recorded_files} of {steps_in_recorded_files} ({:.1}%)",
        pct(gaps_in_recorded_files, steps_in_recorded_files)
    );
    println!(
        "cache reach: {reach:?}, known {:.1}%, cut {cut}, shape changed {shape_changed}",
        pct(known, steps)
    );
    println!("items: {items}, left {left}, left without a compaction {left_without_compaction}");
    let sizes = ["under 1,000 chars", "1,000 to 10,000", "over 10,000"];
    for (r, name) in results.iter().zip(sizes) {
        r.print(name);
    }
    println!(
        "slowest load: {:.3} s for {} steps",
        slowest.0.as_secs_f64(),
        slowest.1
    );
    println!(
        "largest lifetime: {} item characters in {} items",
        largest.0, largest.1
    );
    println!("all loads: {:.2} s", t.elapsed().as_secs_f64());
}
