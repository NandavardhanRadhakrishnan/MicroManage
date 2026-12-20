//! Builds a session from its files: the top-level agent, its subagents linked to
//! the calls that spawned them, and the session's sign-off status.
//!
//! MicroManage never decides that a session is finished. Only the user's
//! sign-off does, passed in as `finished`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::discovery::{Project, SessionFiles};
use crate::parse::{ParseOutcome, Unparsed};
use crate::time::Ts;
use crate::transcript::{Origin, ToolUse, Transcript, UserMsg};

/// The agent type given to a top-level session.
pub const ORCHESTRATOR: &str = "orchestrator";
const SPAWN_TOOLS: &[&str] = &["Agent", "Task"];
const HANDBACK_TOOL: &str = "SubagentHandback";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMeta {
    pub agent_type: String,
    pub description: String,
    pub tool_use_id: Option<String>,
    pub spawn_depth: u32,
    pub finished: Option<bool>,
    pub is_built_in: Option<bool>,
}

/// Reads `agent-<id>.meta.json`.
pub fn read_meta(path: &Path) -> Result<AgentMeta, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read meta: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "meta file is not valid JSON".to_string())?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    Ok(AgentMeta {
        agent_type: s("agentType").ok_or("meta file has no agentType")?,
        description: s("description").unwrap_or_default(),
        tool_use_id: s("toolUseId"),
        spawn_depth: v.get("spawnDepth").and_then(|x| x.as_u64()).unwrap_or(1) as u32,
        finished: v.get("finished").and_then(|x| x.as_bool()),
        is_built_in: v.get("isBuiltIn").and_then(|x| x.as_bool()),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spawn {
    /// The `Agent`/`Task` call in the parent.
    pub tool_use: ToolUse,
    pub subagent_type: String,
    pub description: String,
    pub prompt: String,
    pub background: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    /// `None` for the top-level agent.
    pub agent_id: Option<String>,
    /// [`ORCHESTRATOR`] at the top level, else the meta `agentType`.
    pub agent_type: String,
    pub transcript: Transcript,
    pub meta: Option<AgentMeta>,
    pub spawn: Option<Spawn>,
    /// The child's first user message.
    pub brief: Option<UserMsg>,
    pub handbacks: Vec<ToolUse>,
    pub coordinator_messages: Vec<UserMsg>,
    /// Indices into [`Session::agents`].
    pub children: Vec<usize>,
    pub parent: Option<usize>,
    /// Subagents: meta `finished: true`. Top level: signed off by the user.
    pub finished: bool,
    /// Message ids in this transcript that another file owns. They add no tokens.
    pub copies: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SessionStatus {
    AwaitingSignOff,
    Finished,
    Unparsed(Vec<Unparsed>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub session_id: String,
    /// The parent project's slug (worktrees group under it).
    pub project: String,
    pub worktree_branch: Option<String>,
    /// `[0]` is the top level, then spawn order, depth first. Orphans come last.
    pub agents: Vec<Agent>,
    pub status: SessionStatus,
    /// Subagents whose spawning call was not found.
    pub orphans: Vec<usize>,
}

impl Session {
    /// A run is a top-level session that spawned at least one subagent.
    pub fn is_run(&self) -> bool {
        self.agents.len() > 1
    }

    pub fn start(&self) -> Option<Ts> {
        self.agents
            .iter()
            .filter_map(|a| a.transcript.span())
            .map(|s| s.0)
            .min()
    }

    pub fn end(&self) -> Option<Ts> {
        self.agents
            .iter()
            .filter_map(|a| a.transcript.span())
            .map(|s| s.1)
            .max()
    }

    pub fn is_unparsed(&self) -> bool {
        matches!(self.status, SessionStatus::Unparsed(_))
    }
}

/// Assembles one session. `parsed` maps each transcript path to its outcome; a
/// missing path counts as unreadable. The session's outcomes are taken out of
/// the map. `finished` holds the session ids the user signed off.
pub fn assemble(
    files: &SessionFiles,
    project: &Project,
    parsed: &mut HashMap<PathBuf, ParseOutcome>,
    finished: &HashSet<String>,
) -> Session {
    let signed_off = finished.contains(&files.session_id);
    let mut unparsed = Vec::new();
    let mut take = |path: &PathBuf| -> Option<Transcript> {
        match parsed.remove(path) {
            Some(ParseOutcome::Parsed(t)) => Some(t),
            Some(ParseOutcome::Unparsed(u)) => {
                unparsed.push(u);
                None
            }
            None => {
                unparsed.push(Unparsed {
                    file: path.to_string_lossy().into(),
                    line: 0,
                    version: None,
                    reason: "could not read file".to_string(),
                });
                None
            }
        }
    };

    let top = take(&files.transcript).map(|t| Agent {
        agent_id: None,
        agent_type: ORCHESTRATOR.to_string(),
        transcript: t,
        meta: None,
        spawn: None,
        brief: None,
        handbacks: Vec::new(),
        coordinator_messages: Vec::new(),
        children: Vec::new(),
        parent: None,
        finished: signed_off,
        copies: BTreeSet::new(),
    });
    let mut subs = Vec::new();
    let mut meta_errors = Vec::new();
    for f in &files.subagents {
        let meta = match f.meta.as_deref().map(read_meta) {
            Some(Ok(m)) => Some(m),
            Some(Err(reason)) => {
                meta_errors.push(Unparsed {
                    file: f
                        .meta
                        .as_ref()
                        .map(|p| p.to_string_lossy().into())
                        .unwrap_or_default(),
                    line: 0,
                    version: None,
                    reason,
                });
                None
            }
            None => None,
        };
        if let Some(t) = take(&f.transcript) {
            subs.push(subagent(f.agent_id.clone(), t, meta));
        }
    }
    unparsed.extend(meta_errors);

    let mut agents: Vec<Agent> = top.into_iter().chain(subs).collect();
    let orphans = link(&mut agents);
    mark_copies(&mut agents);

    let status = if !unparsed.is_empty() {
        SessionStatus::Unparsed(unparsed)
    } else if signed_off {
        SessionStatus::Finished
    } else {
        SessionStatus::AwaitingSignOff
    };
    Session {
        session_id: files.session_id.clone(),
        project: project.parent_slug.clone(),
        worktree_branch: project.worktree_branch.clone(),
        agents,
        status,
        orphans,
    }
}

fn subagent(agent_id: String, transcript: Transcript, meta: Option<AgentMeta>) -> Agent {
    let brief = transcript.user_messages().next().cloned();
    let handbacks = transcript
        .tool_uses()
        .filter(|u| u.name == HANDBACK_TOOL)
        .cloned()
        .collect();
    let coordinator_messages = transcript
        .user_messages()
        .filter(|u| u.origin == Origin::Coordinator)
        .cloned()
        .collect();
    Agent {
        agent_id: Some(agent_id),
        agent_type: meta
            .as_ref()
            .map(|m| m.agent_type.clone())
            .unwrap_or_else(|| "unknown".to_string()),
        finished: meta.as_ref().and_then(|m| m.finished) == Some(true),
        transcript,
        meta,
        spawn: None,
        brief,
        handbacks,
        coordinator_messages,
        children: Vec::new(),
        parent: None,
        copies: BTreeSet::new(),
    }
}

/// Links each subagent to the agent holding its spawning call, then orders the
/// agents depth first by spawn time. Returns the orphans' new indices.
fn link(agents: &mut Vec<Agent>) -> Vec<usize> {
    if agents.is_empty() || agents[0].agent_id.is_some() {
        // No top-level transcript: every subagent is an orphan.
        return (0..agents.len()).collect();
    }
    // tool_use id -> (index of the agent that made the call, the call)
    let mut calls: HashMap<String, (usize, ToolUse)> = HashMap::new();
    for (i, a) in agents.iter().enumerate() {
        for u in a
            .transcript
            .tool_uses()
            .filter(|u| SPAWN_TOOLS.contains(&u.name.as_str()))
        {
            calls.insert(u.id.clone(), (i, u.clone()));
        }
    }
    let mut parent_of = vec![None; agents.len()];
    for (i, a) in agents.iter_mut().enumerate().skip(1) {
        let Some(id) = a.meta.as_ref().and_then(|m| m.tool_use_id.clone()) else {
            continue;
        };
        let Some((p, call)) = calls.get(&id) else {
            continue;
        };
        if *p == i {
            continue;
        }
        let input = |k: &str| call.input_str(k).unwrap_or_default().to_string();
        a.spawn = Some(Spawn {
            subagent_type: call
                .input_str("subagent_type")
                .map(str::to_string)
                .unwrap_or_else(|| a.agent_type.clone()),
            description: input("description"),
            prompt: input("prompt"),
            background: call
                .input
                .get("run_in_background")
                .and_then(|b| b.as_bool())
                == Some(true),
            tool_use: call.clone(),
        });
        parent_of[i] = Some(*p);
    }
    // Children of each agent in spawn order (call time, then line).
    let mut kids: Vec<Vec<usize>> = vec![Vec::new(); agents.len()];
    for (i, p) in parent_of.iter().enumerate() {
        if let Some(p) = p {
            kids[*p].push(i);
        }
    }
    for k in &mut kids {
        k.sort_by_key(|&i| {
            let u = &agents[i]
                .spawn
                .as_ref()
                .expect("linked agents have a spawn")
                .tool_use;
            (u.at.ts, u.at.line.clone())
        });
    }
    // Depth-first order from the top. `seen` guards against cycles.
    let mut order = Vec::new();
    let mut seen = vec![false; agents.len()];
    let mut stack = vec![0];
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        order.push(i);
        stack.extend(kids[i].iter().rev());
    }
    let mut orphans_old: Vec<usize> = (0..agents.len()).filter(|&i| !seen[i]).collect();
    orphans_old.sort_by_key(|&i| agents[i].agent_id.clone());
    order.extend(&orphans_old);

    let mut new_index = vec![0; agents.len()];
    for (new, &old) in order.iter().enumerate() {
        new_index[old] = new;
    }
    let mut taken: Vec<Option<Agent>> = std::mem::take(agents).into_iter().map(Some).collect();
    for &old in &order {
        let mut a = taken[old]
            .take()
            .expect("each agent appears once in the order");
        a.parent = parent_of[old].filter(|_| seen[old]).map(|p| new_index[p]);
        a.children = kids[old].iter().map(|&k| new_index[k]).collect();
        if !seen[old] {
            a.spawn = None;
        }
        agents.push(a);
    }
    orphans_old.iter().map(|&i| new_index[i]).collect()
}

/// A message id in more than one file of the session counts once. The owner is
/// the copy with the earliest line, then the file that ends first (a resumed
/// session copies history with its timestamps and goes on after the original),
/// then the smaller path.
fn mark_copies(agents: &mut [Agent]) {
    type Key = (Ts, Ts, std::sync::Arc<str>);
    let mut owner: HashMap<String, (Key, usize)> = HashMap::new();
    for (i, a) in agents.iter().enumerate() {
        let file_end = a.transcript.span().map_or(0, |s| s.1);
        for r in a.transcript.responses() {
            let key: Key = (r.lines[0].ts, file_end, r.lines[0].line.file.clone());
            owner
                .entry(r.message_id.clone())
                .and_modify(|cur| {
                    if key < cur.0 {
                        *cur = (key.clone(), i);
                    }
                })
                .or_insert((key, i));
        }
    }
    for (i, a) in agents.iter_mut().enumerate() {
        a.copies = a
            .transcript
            .responses()
            .filter(|r| owner.get(&r.message_id).is_some_and(|o| o.1 != i))
            .map(|r| r.message_id.clone())
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::discover;
    use crate::parse::parse_file;

    fn projects() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/projects")
    }

    pub(crate) fn load(session: &str, signed_off: bool) -> Session {
        let all = discover(&projects()).unwrap();
        let (project, files) = all
            .iter()
            .flat_map(|p| p.sessions.iter().map(move |s| (p, s)))
            .find(|(_, s)| s.session_id == session)
            .unwrap();
        let mut parsed = HashMap::new();
        for p in
            std::iter::once(&files.transcript).chain(files.subagents.iter().map(|a| &a.transcript))
        {
            parsed.insert(p.clone(), parse_file(p).unwrap());
        }
        let finished: HashSet<String> = if signed_off {
            [session.to_string()].into()
        } else {
            HashSet::new()
        };
        assemble(files, project, &mut parsed, &finished)
    }

    fn types(s: &Session) -> Vec<&str> {
        s.agents.iter().map(|a| a.agent_type.as_str()).collect()
    }

    #[test]
    fn links_children_by_tool_use_id() {
        let s = load("s-orchestrator", true);
        assert_eq!(types(&s), ["orchestrator", "code-reviewer", "test-writer"]);
        assert_eq!(s.agents[0].children, [1, 2]);
        assert_eq!(s.agents[1].parent, Some(0));
        let spawns: Vec<_> = s.agents[1..]
            .iter()
            .map(|a| a.spawn.as_ref().unwrap())
            .collect();
        assert_eq!(spawns[0].tool_use.name, "Agent");
        assert_eq!(spawns[1].tool_use.name, "Task");
        assert_eq!(spawns[0].subagent_type, "code-reviewer");
        assert_eq!(spawns[0].description, "Review parser changes");
        assert!(!spawns[0].background);
        assert!(s.orphans.is_empty());
        assert!(s.is_run());
        assert_eq!(s.project, "-work-alpha");
    }

    #[test]
    fn brief_is_first_user_line() {
        let s = load("s-orchestrator", true);
        let a = &s.agents[1];
        assert_eq!(
            a.brief.as_ref().unwrap().text,
            a.spawn.as_ref().unwrap().prompt
        );
        assert!(s.agents[0].brief.is_none());
    }

    #[test]
    fn handback_and_coordinator() {
        let s = load("s-background", true);
        let child = &s.agents[1];
        assert_eq!(child.handbacks.len(), 2);
        assert_eq!(child.coordinator_messages.len(), 1);
        assert!(child.spawn.as_ref().unwrap().background);
        assert!(child.finished);
    }

    #[test]
    fn nested_grandchild() {
        let s = load("s-nested", true);
        assert_eq!(types(&s), ["orchestrator", "planner", "researcher"]);
        assert_eq!(s.agents[2].parent, Some(1));
        assert_eq!(s.agents[1].children, [2]);
        assert_eq!(s.agents[2].meta.as_ref().unwrap().spawn_depth, 2);
    }

    #[test]
    fn orphan_subagent_is_kept() {
        let s = load("s-orphan", true);
        assert_eq!(s.agents.len(), 2);
        assert_eq!(s.orphans, [1]);
        assert_eq!(s.agents[1].parent, None);
        assert_eq!(s.agents[1].agent_type, "helper");
        assert!(s.agents[1].spawn.is_none());
    }

    #[test]
    fn unfinished_child() {
        let s = load("s-unfinished", true);
        assert!(!s.agents[1].finished);
        assert!(s.agents[0].finished);
    }

    #[test]
    fn never_finished_without_signoff() {
        let s = load("s-orchestrator", false);
        assert_eq!(s.status, SessionStatus::AwaitingSignOff);
        assert!(!s.agents[0].finished);
    }

    #[test]
    fn signed_off_is_finished() {
        assert_eq!(load("s-orchestrator", true).status, SessionStatus::Finished);
    }

    #[test]
    fn unparsed_child_marks_session() {
        let s = load("s-unknown-format", true);
        let SessionStatus::Unparsed(u) = &s.status else {
            panic!("{:?}", s.status)
        };
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].version.as_deref(), Some("9.0.0"));
        assert!(s.is_unparsed());
    }

    #[test]
    fn solo_is_not_a_run() {
        let s = load("s-solo", true);
        assert!(!s.is_run());
        assert!(s.start().unwrap() < s.end().unwrap());
    }

    #[test]
    fn worktree_groups_under_parent() {
        let s = load("s-worktree", true);
        assert_eq!(s.project, "-work-alpha");
        assert_eq!(s.worktree_branch.as_deref(), Some("feature-x"));
    }

    #[test]
    fn message_in_two_files_is_owned_by_the_file_that_ends_first() {
        // Copy the child's first response line into the parent file.
        let dir = tempfile::tempdir().unwrap();
        let dst = dir.path().join("-work-alpha");
        std::fs::create_dir_all(dst.join("s-worktree/subagents")).unwrap();
        let wt = projects().join("-work-alpha--claude-worktrees-feature-x");
        let child_dir = wt.join("s-worktree/subagents");
        let mut child_line = String::new();
        for e in std::fs::read_dir(&child_dir).unwrap() {
            let p = e.unwrap().path();
            std::fs::copy(
                &p,
                dst.join("s-worktree/subagents")
                    .join(p.file_name().unwrap()),
            )
            .unwrap();
            if p.extension().is_some_and(|x| x == "jsonl") {
                let text = std::fs::read_to_string(&p).unwrap();
                child_line = text
                    .lines()
                    .find(|l| l.contains("\"assistant\""))
                    .unwrap()
                    .to_string();
            }
        }
        let parent = std::fs::read_to_string(wt.join("s-worktree.jsonl")).unwrap();
        std::fs::write(
            dst.join("s-worktree.jsonl"),
            format!("{parent}{child_line}\n"),
        )
        .unwrap();

        let all = discover(dir.path()).unwrap();
        let files = &all[0].sessions[0];
        let mut parsed = HashMap::new();
        for p in
            std::iter::once(&files.transcript).chain(files.subagents.iter().map(|a| &a.transcript))
        {
            parsed.insert(p.clone(), parse_file(p).unwrap());
        }
        let s = assemble(files, &all[0], &mut parsed, &HashSet::new());
        // Same timestamp in both files: the child ends first, so it owns the message
        // and the parent's line is the copy.
        assert_eq!(s.agents[0].copies.len(), 1);
        assert_eq!(s.agents[1].copies.len(), 0);
    }
}
