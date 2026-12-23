use super::*;
use crate::{index::tests::indexed_fixtures, transcript::Event};

fn line(n: u32) -> LineRef {
    LineRef {
        file: "test.jsonl".into(),
        line: n,
    }
}

fn write(member: usize, ts: i64, ttl: i64) -> Write {
    Write {
        ts,
        ttl,
        member,
        size: 120,
        line: line(member as u32 + 1),
    }
}

#[test]
fn cache_uses_original_ttl_and_keeps_both_lines() {
    for ttl in [300_000, 3_600_000] {
        for delay in [0, ttl - 1, ttl] {
            let mut members = [Member::default(), Member::default()];
            cache(
                &mut members,
                vec![write(1, delay, 300_000), write(0, 0, ttl)],
            );
            assert!(members[0].findings.is_empty());
            if delay == ttl - 1 {
                let f = &members[1].findings[0];
                assert_eq!((f.kind, f.tokens, f.ms), (Kind::Cache, 120, 0));
                assert_eq!(f.sources, [src(&line(1)), src(&line(2))]);
                assert_eq!(
                    f.occurrences[0].rule,
                    Rule::Cache {
                        ttl_ms: ttl,
                        gap_ms: delay
                    }
                );
            } else {
                assert!(members[1].findings.is_empty());
            }
        }
    }
}

#[test]
fn cache_matches_exact_size_and_agent_type_and_preserves_longer_entry() {
    let mut members: [Member; 5] = Default::default();
    members[1].agent = "other".into();
    cache(
        &mut members,
        vec![
            write(0, 0, 3_600_000),
            write(1, 1, 300_000),
            Write {
                size: 121,
                ..write(2, 2, 300_000)
            },
            write(3, 3, 300_000),
            write(4, 400_000, 300_000),
        ],
    );
    assert!(members[..3].iter().all(|m| m.findings.is_empty()));
    assert_eq!(members[3].findings[0].tokens, 120);
    assert_eq!(
        members[4].findings[0].sources,
        [src(&line(1)), src(&line(5))]
    );
}

#[test]
fn rollup_sums_costs_and_evidence_but_counts_distinct_sessions() {
    let event = || Occurrence::new(Rule::Error { shared: false }, vec![], None);
    let mut members: [Member; 3] = Default::default();
    members[2].session = "clean".into();
    for (i, m) in members[..2].iter_mut().enumerate() {
        m.record(
            Kind::Error,
            "Read".into(),
            25,
            60,
            vec![src(&line(i as u32 + 1))],
            event(),
        );
    }
    members[0].record(
        Kind::Error,
        "Read".into(),
        10,
        5,
        vec![src(&line(3))],
        event(),
    );
    members[0].record(
        Kind::Error,
        "Write".into(),
        1,
        1,
        vec![src(&line(4))],
        event(),
    );
    let rows = aggregate(&members, |m| &m.group);
    assert_eq!(rows.len(), 2);
    let row = &rows[0];
    assert_eq!((row.affected, row.total), (1, 2));
    let f = &row.finding;
    assert_eq!(
        (f.target.as_str(), f.count, f.ms, f.tokens),
        ("Read", 3, 60, 125)
    );
    assert_eq!(f.sources, [src(&line(1)), src(&line(3)), src(&line(2))]);
}

#[test]
fn baseline_excludes_entire_current_session_and_respects_opt_outs() {
    assert_eq!(ratio(1, 0), None);
    let index = indexed_fixtures();
    let sessions = ["s-respawn", "s-orchestrator"].map(|id| index.session(id).unwrap().unwrap());
    let mut groups = Groups::default();
    let report = analyze(&sessions, &groups);
    let reviewers: Vec<_> = report
        .members
        .iter()
        .filter(|m| m.group == "code-reviewer")
        .collect();
    assert_eq!(reviewers.len(), 3);
    assert!(reviewers[0].brief.is_some());
    assert_eq!(reviewers[0].brief, reviewers[1].brief);
    let key = Ratio::CacheHit;
    let stats = report.baseline(reviewers[0], key).unwrap();
    assert_eq!(stats.value.n, 1);
    assert_eq!(stats.value.median, reviewers[2].ratios[&key].value);
    assert_eq!(stats.sources, reviewers[2].ratios[&key].sources);
    assert_eq!(report.baseline(reviewers[2], key).unwrap().value.n, 2);
    groups.excluded.insert(reviewers[2].id.clone());
    let excluded = analyze(&sessions, &groups);
    assert!(excluded.baseline(reviewers[0], key).is_none());
    groups.excluded.clear();
    groups.excluded_groups.insert("code-reviewer".into());
    let excluded = analyze(&sessions, &groups);
    assert!(excluded.baseline(reviewers[2], key).is_none());
}

#[test]
fn exact_label_applies_to_whole_session_unless_overridden() {
    let mut s = indexed_fixtures()
        .session("s-orchestrator")
        .unwrap()
        .unwrap();
    let commands = [
        ": micromanage one",
        ": micromanage review-2",
        ": micromanage invalid && echo hi",
        "echo : micromanage invalid",
    ];
    for (u, command) in s.agents[0]
        .transcript
        .events
        .iter_mut()
        .filter_map(|e| match e {
            Event::Response(r) => Some(&mut r.tool_uses),
            _ => None,
        })
        .flatten()
        .zip(commands)
    {
        u.name = "Bash".into();
        u.input = serde_json::json!({"command":command});
    }
    assert_eq!(label(&s), Some("review-2"));
    let mut groups = Groups::default();
    let report = analyze(std::slice::from_ref(&s), &groups);
    assert!(report.members.iter().all(|m| m.group == "review-2"));
    groups
        .names
        .insert(report.members[1].id.clone(), "manual".into());
    groups.excluded_groups.insert("review-2".into());
    let sessions = [s];
    let updated = analyze(&sessions, &groups);
    assert_eq!(updated.members[1].group, "manual");
    assert_eq!(updated.members[0].group, "review-2");

    // Splitting one member leaves a mixed group, even when excluded from baselines.
    use crate::{
        history::Metric,
        version::{DefVersion, VersionResolver},
    };
    let mut rows = history::rows(
        &sessions,
        &groups,
        &mut VersionResolver::new(),
        &crate::prices::default_table(),
    );
    assert_eq!(
        history::keys(&rows),
        [("review-2".into(), 2), ("manual".into(), 1)]
    );
    for row in &mut rows {
        assert_eq!(row.group, updated.members[row.agent].group);
        row.version = DefVersion::Commit {
            hash: if row.orchestrator { "a" } else { "b" }.into(),
            time: 0,
        };
    }
    let cohort: Vec<_> = history::group_rows(&rows, Some("review-2"))
        .map(|(_, r)| r)
        .collect();
    let trend = history::weekly_trend(&cohort, Metric::WallMs);
    assert_eq!(trend[0].stats.n, 2);
    let comparison = history::compare_versions(&cohort, "a", "b", Metric::WallMs);
    assert_eq!((comparison.a.unwrap().n, comparison.b.unwrap().n), (1, 1));
    let selected = [(sessions[0].session_id.clone(), 0)].into();
    let (deltas, _) = crate::deltas::event_deltas(&cohort, &selected);
    assert!(!deltas.is_empty());
    assert!(
        deltas
            .iter()
            .all(|d| (d.selected_total, d.rest_total) == (1, 1))
    );
}

#[test]
fn repeated_read_is_charged_once_even_when_both_children_read_the_file() {
    let s = indexed_fixtures()
        .session("s-orchestrator")
        .unwrap()
        .unwrap();
    let report = analyze(&[s], &Groups::default());
    let ranked = report.ranked("s-orchestrator");
    let (reviewer, permission) = ranked[0];
    assert_eq!(reviewer.agent, "code-reviewer");
    assert_eq!(
        (permission.kind, permission.target.as_str()),
        (Kind::Permission, "Bash")
    );
    assert_eq!(
        (permission.count, permission.ms, permission.tokens),
        (1, 20_000, 0)
    );
    assert!(permission.sources.len() >= 2);
    let (parent, repeated) = ranked
        .iter()
        .find(|(_, f)| f.kind == Kind::Repeated)
        .unwrap();
    assert_eq!(parent.index, 0);
    assert_eq!((repeated.count, repeated.ms), (1, 100));
    assert!(repeated.target.contains("lexer.rs"));
    assert!(
        repeated
            .sources
            .iter()
            .any(|s| s.at.file.contains("subagents"))
    );
    assert!(
        repeated
            .sources
            .iter()
            .any(|s| s.at.file.ends_with("s-orchestrator.jsonl"))
    );
    assert!(ranked.iter().any(|(_, f)| f.kind == Kind::Overlap));
    assert!(ranked.iter().any(|(_, f)| f.kind == Kind::Rediscovery));
    assert!(
        !parent
            .measures
            .iter()
            .any(|m| matches!(m.value, Fact::SerialMs(_)))
    );
    assert_eq!(parent.ratios[&Ratio::RepeatShare].value, 1. / 5.);
    for (key, value) in [
        (Ratio::CacheHit, 4800. / 6312.),
        (Ratio::WaitShare, 20_000. / 29_600.),
        (Ratio::TokensPerCall, 6712. / 3.),
        (Ratio::ErrorShare, 0.),
        (Ratio::PeakShare, 1700. / 200_000.),
        (
            Ratio::HandbackPerToken,
            "Found 2 issues in parser.rs.".len() as f64 / 6712.,
        ),
    ] {
        assert_eq!(reviewer.ratios[&key].value, value, "{key:?}");
        assert!(!reviewer.ratios[&key].sources.is_empty());
    }
    assert!(reviewer.measures.iter().any(|m| matches!(
        m.value,
        Fact::Context {
            read: 1600,
            change: 100
        }
    ) && m.sources.len() == 2));
    assert!(
        reviewer
            .measures
            .iter()
            .any(|m| matches!(&m.value,Fact::Result{tool,chars:15} if tool=="Bash"))
    );
}

#[test]
fn failed_tools_share_one_responses_usage() {
    let mut s = indexed_fixtures()
        .session("s-orchestrator")
        .unwrap()
        .unwrap();
    for event in &mut s.agents[0].transcript.events {
        if let Event::ToolResult(r) = event
            && r.agent.is_some()
        {
            r.is_error = true;
        }
    }
    let report = analyze(&[s], &Groups::default());
    let parent = &report.members[0];
    let errors: Vec<_> = parent
        .findings
        .iter()
        .filter(|f| f.kind == Kind::Error)
        .collect();
    assert_eq!(errors.len(), 2);
    assert_eq!(
        errors
            .iter()
            .filter(|e| e.occurrences[0].rule == Rule::Error { shared: true })
            .count(),
        1
    );
    assert_eq!(errors.iter().map(|f| f.tokens).sum::<u64>(), 2405);
    assert!(
        errors
            .iter()
            .all(|f| f.count == 1 && f.ms > 0 && f.sources.len() >= 2)
    );
    assert_eq!(parent.ratios[&Ratio::ErrorShare].value, 2. / 5.);
}

#[test]
fn serial_siblings_and_all_handbacks_are_measures() {
    let index = indexed_fixtures();
    let mut serial = index.session("s-respawn").unwrap().unwrap();
    serial.agents[0].transcript.compactions = [2, 4]
        .map(|n| At {
            line: line(n),
            ts: n.into(),
        })
        .to_vec();
    let background = index.session("s-background").unwrap().unwrap();
    let report = analyze(&[serial, background], &Groups::default());
    let parent = &report.members[0];
    assert!(
        parent
            .measures
            .iter()
            .any(|m| matches!(m.value, Fact::SerialMs(5450)) && !m.sources.is_empty())
    );
    assert!(
        parent
            .measures
            .iter()
            .any(|m| matches!(m.value, Fact::Compactions(2))
                && m.sources == [src(&line(2)), src(&line(4))])
    );
    let writer = report
        .members
        .iter()
        .find(|m| m.agent == "doc-writer")
        .unwrap();
    assert!(
        writer
            .measures
            .iter()
            .any(|m| matches!(m.value, Fact::Delegation { chars: 33, .. }))
    );
}

#[test]
fn solo_and_unfinished_agents_participate_and_unparsed_sessions_do_not() {
    let report = analyze(&indexed_fixtures().sessions().unwrap(), &Groups::default());
    assert!(report.members.iter().any(|m| m.session == "s-solo"));
    assert!(
        report
            .members
            .iter()
            .any(|m| m.session == "s-unfinished" && m.index > 0)
    );
    assert!(
        !report
            .members
            .iter()
            .any(|m| matches!(m.session.as_str(), "s-truncated" | "s-unknown-format"))
    );
}

#[test]
fn copied_calls_do_not_create_repeats_on_either_side_of_a_match() {
    let mut s = indexed_fixtures()
        .session("s-orchestrator")
        .unwrap()
        .unwrap();
    let parent = &mut s.agents[0];
    parent
        .copies
        .extend(parent.transcript.responses().map(|r| r.message_id.clone()));
    let report = analyze(&[s], &Groups::default());
    assert!(!report.members[0].ratios.contains_key(&Ratio::RepeatShare));
    assert!(
        !report
            .rollup
            .iter()
            .any(|r| matches!(r.finding.kind, Kind::Rediscovery | Kind::Repeated))
    );
    assert!(
        report
            .rollup
            .iter()
            .any(|r| r.finding.kind == Kind::Overlap)
    );
}

#[test]
fn agent_scope_ignores_merged_and_split_groups_and_counts_only_matching_sessions() {
    let sessions: Vec<_> = indexed_fixtures()
        .sessions()
        .unwrap()
        .into_iter()
        .filter(|s| s.project == "-work-alpha")
        .collect();
    let before = analyze(&sessions, &Groups::default());
    let mut groups = Groups::default();
    for m in &before.members {
        groups.names.insert(
            m.id.clone(),
            if m.index == 1 { "first" } else { "merged" }.into(),
        );
    }
    let after = analyze(&sessions, &groups);
    let name = "code-reviewer";
    let expected: Vec<_> = before.rollup.iter().filter(|r| r.group == name).collect();
    let rows = after.ranking(Some("-work-alpha"), Some(name));
    assert!(!rows.is_empty());
    assert_eq!(expected.len(), rows.len());
    for (a, b) in expected.into_iter().zip(rows) {
        assert_eq!(
            (a.total, a.affected, a.finding.ms, a.finding.tokens),
            (b.total, b.affected, b.finding.ms, b.finding.tokens)
        );
        assert_eq!(a.finding.sources, b.finding.sources);
        assert_eq!(b.group, name);
    }
}

#[test]
fn rollups_keep_rules_costs_and_links_for_each_occurrence() {
    let sessions = indexed_fixtures().sessions().unwrap();
    let report = analyze(&sessions, &Groups::default());
    let mut rules = Vec::new();
    for row in &report.rollup {
        let f = &row.finding;
        assert_eq!(f.count as usize, f.occurrences.len());
        assert_eq!(f.ms, f.occurrences.iter().map(|o| o.ms).sum::<u64>());
        assert_eq!(
            f.tokens,
            f.occurrences.iter().map(|o| o.tokens).sum::<u64>()
        );
        for o in &f.occurrences {
            rules.push(o.rule);
            assert!(!o.session.is_empty());
            assert!(!o.points.is_empty());
            for at in o.points.iter().map(|p| &p.at).chain(o.end.iter()) {
                assert!(f.sources.iter().any(|s| s.at == at.line));
            }
            if matches!(o.rule, Rule::SiblingCall | Rule::SiblingFile) {
                assert_ne!(o.points[0].agent, o.points.last().unwrap().agent);
            }
        }
    }
    assert!(rules.contains(&Rule::Permission));
    assert!(rules.contains(&Rule::ParentLookup));
    assert!(
        rules
            .iter()
            .any(|r| matches!(r, Rule::SiblingCall | Rule::SiblingFile))
    );
    assert!(
        rules
            .iter()
            .any(|r| matches!(r, Rule::SamePrompt | Rule::SameDescription))
    );
    assert!(
        rules
            .iter()
            .any(|r| matches!(r, Rule::AfterHandback | Rule::AfterResult))
    );
}

#[test]
fn project_scope_separates_same_named_folders_and_agent_types() {
    let index = indexed_fixtures();
    let first = index.session("s-orchestrator").unwrap().unwrap();
    let mut second = first.clone();
    second.project = "other-alpha".into();
    second.session_id = "another".into();
    let report = analyze(&[first, second], &Groups::default());
    assert_eq!(report.projects.len(), 2);
    for (project, id) in [
        ("-work-alpha", "s-orchestrator"),
        ("other-alpha", "another"),
    ] {
        for agent in [None, Some("code-reviewer")] {
            let rows = report.ranking(Some(project), agent);
            assert!(!rows.is_empty());
            assert!(
                rows.iter()
                    .all(|r| r.total == 1 && r.finding.occurrences.iter().all(|e| e.session == id))
            );
        }
    }
    assert!(report.ranking(None, None).iter().any(|r| r.total == 2));
    assert!(
        report
            .ranking(Some("other-alpha"), Some("missing"))
            .is_empty()
    );
}
