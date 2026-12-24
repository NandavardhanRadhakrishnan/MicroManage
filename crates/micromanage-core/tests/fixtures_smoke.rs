//! The fixture set is well formed and matches its generator.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn every_jsonl_line_is_json_except_truncated() {
    let mut all = Vec::new();
    files(&fixtures().join("projects"), &mut all);
    let jsonl: Vec<_> = all
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    assert_eq!(jsonl.len(), 22);
    for path in jsonl {
        let text = std::fs::read_to_string(path).unwrap();
        let bad: Vec<_> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| serde_json::from_str::<serde_json::Value>(l).is_err())
            .map(|(i, _)| i + 1)
            .collect();
        let truncated = path.file_name().unwrap() == "s-truncated.jsonl";
        assert_eq!(
            bad,
            if truncated { vec![3] } else { vec![] },
            "{}",
            path.display()
        );
    }
}

#[test]
fn generator_is_deterministic() {
    let out = tempfile::tempdir().unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/gen_fixtures.py");
    let python = ["python3", "python"].into_iter().find(|py| {
        Command::new(py)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    let Some(python) = python else {
        eprintln!("skipped: no python on PATH");
        return;
    };
    let status = Command::new(python)
        .arg("-I")
        .arg(&script)
        .arg(out.path())
        .status()
        .unwrap();
    assert!(status.success());
    for folder in ["projects", "lifetime/projects"] {
        let (mut want, mut got) = (Vec::new(), Vec::new());
        files(&fixtures().join(folder), &mut want);
        files(&out.path().join(folder), &mut got);
        assert_eq!(want.len(), got.len());
        for (w, g) in want.iter().zip(&got) {
            assert_eq!(
                std::fs::read(w).unwrap(),
                std::fs::read(g).unwrap(),
                "{}",
                w.display()
            );
        }
    }
}
#[test]
fn lifetime_files_are_json() {
    let mut all = Vec::new();
    files(&fixtures().join("lifetime/projects"), &mut all);
    all.retain(|p| p.extension().is_some_and(|e| e == "jsonl"));
    assert_eq!(all.len(), 13);
    for p in all {
        for line in std::fs::read_to_string(p).unwrap().lines() {
            serde_json::from_str::<serde_json::Value>(line).unwrap();
        }
    }
}
