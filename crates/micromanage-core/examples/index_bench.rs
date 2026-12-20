//! Developer tool: time a first index, a second (no-change) update and loading
//! every session from it. Never used by tests.
//!
//! cargo run -p micromanage-core --release --example index_bench -- <projects_dir> <db_path>

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use micromanage_core::attribution::{run_tokens, segments, time_split};
use micromanage_core::detect::detect;
use micromanage_core::index::Index;

fn main() {
    let mut args = std::env::args().skip(1);
    let projects = PathBuf::from(
        args.next()
            .expect("usage: index_bench <projects_dir> <db_path>"),
    );
    let db = PathBuf::from(
        args.next()
            .expect("usage: index_bench <projects_dir> <db_path>"),
    );
    let _ = std::fs::remove_file(&db);
    let stop = AtomicBool::new(false);

    let t = Instant::now();
    let mut index = Index::open(&db).expect("open index");
    let r = index
        .update(&projects, &stop, &|_| {})
        .expect("first update");
    println!(
        "first update: {:?} in {:.2} s",
        r,
        t.elapsed().as_secs_f64()
    );

    let t = Instant::now();
    let mut index = Index::open(&db).expect("reopen index");
    let r = index
        .update(&projects, &stop, &|_| {})
        .expect("second update");
    println!(
        "reopen + update: {:?} in {:.2} s",
        r,
        t.elapsed().as_secs_f64()
    );

    let t = Instant::now();
    let sessions = index.sessions().expect("sessions");
    let runs = sessions.iter().filter(|s| s.is_run()).count();
    let copies: usize = sessions
        .iter()
        .flat_map(|s| &s.agents)
        .map(|a| a.copies.len())
        .sum();
    println!(
        "sessions(): {} sessions, {} runs, {} copied messages, in {:.2} s",
        sessions.len(),
        runs,
        copies,
        t.elapsed().as_secs_f64()
    );
    let size = std::fs::metadata(&db).map(|m| m.len()).unwrap_or(0);
    println!("index file: {:.1} MB", size as f64 / 1e6);

    let t = Instant::now();
    let (mut agents, mut broken) = (0, 0);
    let (mut wall, mut model, mut tools, mut waiting, mut other, mut tokens) =
        (0i64, 0i64, 0i64, 0i64, 0i64, 0u64);
    for s in sessions.iter().filter(|s| !s.is_unparsed()) {
        tokens += run_tokens(s).value.total();
        for i in 0..s.agents.len() {
            let v = time_split(&segments(s, i)).value;
            agents += 1;
            if v.model_ms + v.tools_total() + v.waiting_total() + v.other_ms != v.wall_ms {
                broken += 1;
            }
            wall += v.wall_ms;
            model += v.model_ms;
            tools += v.tools_total();
            waiting += v.waiting_total();
            other += v.other_ms;
        }
    }
    let pct = |x: i64| 100.0 * x as f64 / wall.max(1) as f64;
    println!(
        "attribution: {agents} agents ({broken} not summing to wall), model {:.1}%, tools {:.1}%, waiting {:.1}%, other {:.1}%, {tokens} tokens, in {:.2} s",
        pct(model),
        pct(tools),
        pct(waiting),
        pct(other),
        t.elapsed().as_secs_f64()
    );

    let mut kinds = std::collections::BTreeMap::new();
    for s in sessions.iter().filter(|s| !s.is_unparsed()) {
        for f in detect(s) {
            *kinds.entry(format!("{:?}", f.kind)).or_insert(0) += 1;
        }
    }
    println!("flags: {kinds:?}");

    let t = Instant::now();
    let q = micromanage_core::search::parse_query("tool:Read").expect("query");
    let r = index.search(&q, None, 100, 0).expect("search");
    let h = index.histogram(&q, None, 60).expect("histogram");
    let f = index
        .field_counts(
            &micromanage_core::search::Query::default(),
            micromanage_core::search::Field::Tool,
            10,
        )
        .expect("field counts");
    println!(
        "search tool:Read: {} matches, {} histogram slices, top tool {:?}, in {:.3} s",
        r.total,
        h.len(),
        f.first(),
        t.elapsed().as_secs_f64()
    );
}
