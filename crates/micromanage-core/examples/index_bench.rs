//! Developer tool: time a first index, a second (no-change) update and loading
//! every session from it. Never used by tests.
//!
//! cargo run -p micromanage-core --release --example index_bench -- <projects_dir> <db_path>

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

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
}
