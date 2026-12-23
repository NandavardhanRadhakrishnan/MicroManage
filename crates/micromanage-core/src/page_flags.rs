//! The delegation flags shown on one agent's Lifetime page: which flags
//! belong to the agent, at which of its steps, and the two calls each one
//! compares. Matching is by call id only.

use crate::breakdown::{Call, RunBreakdown};
use crate::detect::{Flag, detect};
use crate::lifetime_page::LifetimePage;
use crate::run::Session;
use crate::transcript::ToolUse;

#[derive(Debug, Clone, PartialEq)]
pub struct PageFlag {
    pub flag: Flag,
    /// The page's step that made this agent's call. A flag on the call that
    /// spawned the agent is at step 0, where the brief arrives.
    pub step: usize,
    /// The earlier call, then the flagged one, each with the agent that made it.
    pub calls: [(usize, Call); 2],
}

/// Whether one of the flag's calls spawned `agent`.
fn spawned_by(f: &Flag, session: &Session, agent: usize) -> bool {
    let spawn = session.agents[agent].spawn.as_ref();
    spawn.is_some_and(|s| s.tool_use.id == f.call.id || s.tool_use.id == f.other_call.id)
}

/// The two calls a flag compares, found in the transcripts. A spawn is a call
/// in the parent's transcript, so both of a respawn's calls are the parent's.
pub fn flag_calls(session: &Session, run: &RunBreakdown, f: &Flag) -> [(usize, Call); 2] {
    let find = |i: usize, u: &ToolUse| {
        let result = session.agents[i]
            .transcript
            .tool_results()
            .find(|r| r.tool_use_id == u.id);
        (i, Call::from_use(u, result, run.lanes[i].span.1))
    };
    let owner = if matches!(f.call.name.as_str(), "Agent" | "Task") {
        f.agent
    } else {
        f.other_agent
    };
    [find(owner, &f.other_call), find(f.agent, &f.call)]
}

/// Every flag with a call made at one of the page's steps, or with the call
/// that spawned `agent`, in step order. Flags at one step keep the detector's order.
pub fn page_flags(
    session: &Session,
    run: &RunBreakdown,
    page: &LifetimePage,
    agent: usize,
) -> Vec<PageFlag> {
    let step_of = |id: &str| (page.steps.iter()).position(|s| s.calls.iter().any(|c| c.id == id));
    let mut out: Vec<PageFlag> = detect(session)
        .into_iter()
        .filter_map(|flag| {
            // The flagged call first: both calls of a respawn are the parent's.
            let own = [&flag.call.id, &flag.other_call.id];
            let step = match own.into_iter().find_map(|id| step_of(id)) {
                Some(step) => step,
                None if spawned_by(&flag, session, agent) => 0,
                None => return None,
            };
            let calls = flag_calls(session, run, &flag);
            Some(PageFlag { flag, step, calls })
        })
        .collect();
    out.sort_by_key(|f| f.step);
    out
}

/// The flag that compares these two calls: the flagged one, then the earlier.
pub fn find(flags: &[PageFlag], call_id: &str, other_id: &str) -> Option<usize> {
    flags
        .iter()
        .position(|f| f.flag.call.id == call_id && f.flag.other_call.id == other_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::breakdown::breakdown;
    use crate::detect::FlagKind;
    use crate::findings::analyze;
    use crate::index::Index;
    use crate::lifetime_page::load_page;
    use crate::prices::default_table;

    fn session(folder: &str, id: &str) -> Session {
        let mut index = Index::open_in_memory().unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude")
            .join(folder);
        index.update(&root, &Default::default(), &|_| {}).unwrap();
        index.session(id).unwrap().unwrap()
    }

    fn flags(s: &Session, agent: usize) -> Vec<PageFlag> {
        let run = breakdown(s, &default_table()).unwrap();
        page_flags(s, &run, &load_page(s, agent).unwrap(), agent)
    }

    #[test]
    fn every_findings_link_opens_its_flag_on_the_agents_page() {
        let mut kinds = std::collections::BTreeSet::new();
        for id in ["s-orchestrator", "s-respawn"] {
            let s = session("projects", id);
            let report = analyze(std::slice::from_ref(&s), &Default::default());
            let mut count = 0;
            for (_, finding) in report.ranked(id) {
                for occurrence in &finding.occurrences {
                    for link in &occurrence.delegations {
                        let page = flags(&s, link.agent);
                        let i = find(&page, &link.call_id, &link.other_id).unwrap();
                        let [(first, a), (second, b)] = &page[i].calls;
                        assert_eq!(b.sources[0].at, occurrence.points.last().unwrap().at.line);
                        let first_point = occurrence
                            .points
                            .iter()
                            .any(|p| p.at.line == a.sources[0].at);
                        assert!(first_point);
                        if id == "s-respawn" {
                            assert_eq!((*first, *second), (0, 0));
                        }
                        kinds.insert(page[i].flag.kind);
                        count += 1;
                    }
                }
            }
            assert!(count > 0);
        }
        assert_eq!(kinds.len(), 3);
    }

    #[test]
    fn a_flag_is_at_the_step_that_made_the_agents_call() {
        let s = session("lifetime/projects", "l-handoff");
        let child = flags(&s, 1);
        let at: Vec<_> = child.iter().map(|f| (f.flag.kind, f.step)).collect();
        assert_eq!(
            at,
            [
                (FlagKind::Rediscovery, 0),
                (FlagKind::Rediscovery, 1),
                (FlagKind::RepeatedWork, 4)
            ]
        );
        let parent = flags(&s, 0);
        // The child's read after its follow-up, which the parent repeated.
        // The parent made the earlier call of both rediscoveries.
        let at: Vec<_> = parent.iter().map(|f| (f.flag.kind, f.step)).collect();
        assert_eq!(
            at,
            [
                (FlagKind::Rediscovery, 0),
                (FlagKind::Rediscovery, 1),
                (FlagKind::RepeatedWork, 6)
            ]
        );
    }

    #[test]
    fn steps_are_in_order() {
        let s = session("projects", "s-orchestrator");
        for agent in 0..s.agents.len() {
            let f = flags(&s, agent);
            assert!(f.windows(2).all(|w| w[0].step <= w[1].step));
        }
    }
}
