//! Evidence-backed waste and neutral facts. No comparison of raw consumption.
use crate::transcript::{At, ToolUse};
use crate::{
    attribution,
    detect::{self, FlagKind},
    history::{self, Stats},
    run::Session,
    source::{LineRef, Source, SourceRole, Traced},
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Groups {
    pub names: BTreeMap<String, String>,
    pub excluded: BTreeSet<String>,
    pub excluded_groups: BTreeSet<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Rediscovery,
    Overlap,
    Repeated,
    Cache,
    Permission,
    Error,
}

/// The exact predicate that fired. A single roll-up can combine several rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    ParentLookup,
    SiblingCall,
    SiblingFile,
    AfterHandback,
    AfterResult,
    SamePrompt,
    SameDescription,
    Cache { ttl_ms: i64, gap_ms: i64 },
    Permission,
    Error { shared: bool },
}

#[derive(Debug, Clone)]
pub struct Evidence {
    pub agent: String,
    pub tool: String,
    pub at: At,
}
#[derive(Debug)]
pub struct DelegationLink {
    pub agent: usize,
    pub call_id: String,
    pub other_id: String,
}

#[derive(Debug)]
pub struct Occurrence {
    pub delegations: Vec<DelegationLink>,
    pub session: String,
    pub rule: Rule,
    pub points: Vec<Evidence>,
    pub ms: u64,
    pub tokens: u64,
    pub end: Option<At>,
}
impl Occurrence {
    fn new(rule: Rule, points: Vec<Evidence>, end: Option<At>) -> Self {
        Self {
            session: String::new(),
            delegations: Vec::new(),
            rule,
            points,
            end,
            ms: 0,
            tokens: 0,
        }
    }
}

fn call(s: &Session, i: usize, u: &ToolUse) -> Evidence {
    let a = &s.agents[i];
    let agent = if a.agent_id.is_none() {
        a.agent_type.clone()
    } else {
        let ordinal = s.agents[..=i]
            .iter()
            .filter(|other| other.agent_id.is_some() && other.agent_type == a.agent_type)
            .count();
        format!("{} #{}", a.agent_type, ordinal)
    };
    Evidence {
        agent,
        tool: u.name.clone(),
        at: u.at.clone(),
    }
}

pub fn matched_rule(f: &detect::Flag, s: &Session) -> Rule {
    match f.kind {
        FlagKind::Rediscovery => Rule::ParentLookup,
        FlagKind::SiblingOverlap if f.call.name == f.other_call.name => Rule::SiblingCall,
        FlagKind::SiblingOverlap => Rule::SiblingFile,
        FlagKind::RepeatedWork if matches!(f.call.name.as_str(), "Task" | "Agent") => {
            if f.call
                .input_str("description")
                .is_some_and(|d| Some(d) == f.other_call.input_str("description"))
            {
                Rule::SameDescription
            } else {
                Rule::SamePrompt
            }
        }
        FlagKind::RepeatedWork if s.agents[f.other_agent].handbacks.is_empty() => Rule::AfterResult,
        FlagKind::RepeatedWork => Rule::AfterHandback,
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub occurrences: Vec<Arc<Occurrence>>,
    pub kind: Kind,
    pub target: String,
    pub count: u64,
    pub ms: u64,
    pub tokens: u64,
    pub sources: Vec<Source>,
}
impl Finding {
    fn rank(&self) -> (bool, Reverse<u64>, Reverse<u64>) {
        (
            self.kind == Kind::Cache,
            Reverse(self.ms),
            Reverse(self.tokens),
        )
    }
    fn add(&mut self, other: &Self) {
        self.occurrences.extend_from_slice(&other.occurrences);
        self.count += other.count;
        self.ms += other.ms;
        self.tokens += other.tokens;
        self.sources.extend_from_slice(&other.sources);
    }
}
#[derive(Debug)]
pub struct Rollup {
    pub group: String,
    pub affected: usize,
    pub total: usize,
    pub finding: Finding,
}
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum Ratio {
    CacheHit,
    WaitShare,
    RepeatShare,
    ErrorShare,
    TokensPerCall,
    HandbackPerToken,
    PeakShare,
}
#[derive(Debug)]
pub enum Fact {
    SerialMs(i64),
    Context { read: u64, change: i128 },
    Delegation { chars: u64, tokens: u64 },
    Result { tool: String, chars: u64 },
    Compactions(usize),
}
#[derive(Debug, Default)]
pub struct Member {
    pub project: String,
    pub index: usize,
    pub id: String,
    pub session: String,
    pub agent: String,
    pub group: String,
    pub brief: Option<String>,
    pub findings: Vec<Finding>,
    pub measures: Vec<Traced<Fact>>,
    pub ratios: BTreeMap<Ratio, Traced<f64>>,
    included: bool,
}
#[derive(Debug, Default)]
pub struct Report {
    pub members: Vec<Member>,
    pub rollup: Vec<Rollup>,
    /// Keyed by parent project slug, so worktrees share a scope but unrelated
    /// folders with identical display names stay distinct.
    pub projects: BTreeMap<String, ProjectFindings>,
}
#[derive(Debug, Default)]
pub struct ProjectFindings {
    pub name: String,
    pub rollup: Vec<Rollup>,
    /// Original agent names, independent of user group edits.
    pub by_agent: BTreeMap<String, Vec<Rollup>>,
}
impl Report {
    pub fn ranking(&self, project: Option<&str>, agent: Option<&str>) -> &[Rollup] {
        let Some(slug) = project else {
            return &self.rollup;
        };
        let Some(project) = self.projects.get(slug) else {
            return &[];
        };
        match agent {
            Some(name) => project.by_agent.get(name).map_or(&[], Vec::as_slice),
            None => &project.rollup,
        }
    }

    /// Compute only when inspecting a run. Do not retain a copy of every other
    /// run's source lines for each member of a large cohort.
    pub fn baseline(&self, m: &Member, r: Ratio) -> Option<Traced<Stats>> {
        let peers: Vec<_> = self
            .members
            .iter()
            .filter(|p| p.included && p.group == m.group && p.session != m.session)
            .filter_map(|p| p.ratios.get(&r))
            .collect();
        let stats = history::stats(&peers.iter().map(|p| p.value).collect::<Vec<_>>())?;
        Some(Traced::new(
            stats,
            peers
                .into_iter()
                .flat_map(|p| p.sources.iter().cloned())
                .collect(),
        ))
    }
    pub fn ranked(&self, session: &str) -> Vec<(&Member, &Finding)> {
        let mut rows: Vec<_> = self
            .members
            .iter()
            .filter(|m| m.session == session)
            .flat_map(|m| m.findings.iter().map(move |f| (m, f)))
            .collect();
        rows.sort_by_key(|(_, f)| f.rank());
        rows
    }
}
fn src(line: &LineRef) -> Source {
    Source {
        at: line.clone(),
        role: SourceRole::Counted,
    }
}
fn ratio(n: u64, d: u64) -> Option<f64> {
    (d != 0).then_some(n as f64 / d as f64)
}
impl Member {
    fn record(
        &mut self,
        kind: Kind,
        target: String,
        ms: u64,
        tokens: u64,
        mut sources: Vec<Source>,
        mut event: Occurrence,
    ) {
        event.session = self.session.clone();
        event.ms = ms;
        event.tokens = tokens;
        for p in &event.points {
            if !sources.iter().any(|s| s.at == p.at.line) {
                sources.push(src(&p.at.line));
            }
        }
        let item = Finding {
            occurrences: vec![Arc::new(event)],
            kind,
            target,
            count: 1,
            ms,
            tokens,
            sources,
        };
        if let Some(old) = self
            .findings
            .iter_mut()
            .find(|f| f.kind == kind && f.target == item.target)
        {
            old.add(&item)
        } else {
            self.findings.push(item)
        }
    }
    fn compare(&mut self, key: Ratio, n: u64, d: u64, sources: &[Source]) {
        if let Some(v) = ratio(n, d) {
            self.ratios.insert(key, Traced::new(v, sources.to_vec()));
        }
    }
}

// Exact, inert Bash marker. The last label applies to the whole chat.
fn label(s: &Session) -> Option<&str> {
    s.agents
        .first()?
        .transcript
        .tool_uses()
        .filter(|u| u.name == "Bash")
        .filter_map(|u| {
            let name = u.input_str("command")?.strip_prefix(": micromanage ")?;
            (!name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || "_-.".contains(c)))
            .then_some(name)
        })
        .last()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Write {
    ts: i64,
    line: LineRef,
    member: usize,
    size: u64,
    ttl: i64,
}

impl Groups {
    /// Resolve a session's members once the label is known. Exclusions only
    /// affect baseline eligibility, never membership or history.
    pub(crate) fn resolver<'a>(
        &'a self,
        s: &'a Session,
    ) -> impl Fn(&crate::run::Agent) -> (String, String) + 'a {
        let label = label(s);
        move |a| {
            let id = format!(
                "{}:{}",
                s.session_id,
                a.agent_id.as_deref().unwrap_or_default()
            );
            let group = self
                .names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| label.unwrap_or(&a.agent_type).to_owned());
            (id, group)
        }
    }
}

pub fn analyze(sessions: &[Session], groups: &Groups) -> Report {
    let mut members = Vec::new();
    let mut writes = Vec::new();
    let mut projects = BTreeMap::new();
    for s in sessions.iter().filter(|s| !s.is_unparsed()) {
        // detect matches transcript lines, including history copied on resume.
        // Use the same ownership rule for both sides of a match as for usage.
        let copied: BTreeSet<_> = s
            .agents
            .iter()
            .filter(|a| !a.copies.is_empty())
            .flat_map(|a| {
                a.transcript
                    .responses()
                    .filter(|r| a.copies.contains(&r.message_id))
                    .flat_map(|r| r.tool_uses.iter().map(|u| &u.at.line))
            })
            .collect();
        let mut flags = detect::detect(s);
        flags.retain(|f| {
            !copied.contains(&f.call.at.line) && !copied.contains(&f.other_call.at.line)
        });
        let resolve = groups.resolver(s);
        projects
            .entry(s.project.clone())
            .or_insert_with(|| ProjectFindings {
                name: crate::overview::project_name(s),
                ..Default::default()
            });
        for (i, a) in s.agents.iter().enumerate() {
            let (id, group) = resolve(a);
            let mut m = Member {
                project: s.project.clone(),
                included: !groups.excluded.contains(&id)
                    && !groups.excluded_groups.contains(&group),
                index: i,
                id,
                session: s.session_id.clone(),
                agent: a.agent_type.clone(),
                group,
                brief: a
                    .spawn
                    .as_ref()
                    .map(|sp| sp.prompt.clone())
                    .filter(|v| !v.is_empty())
                    .or_else(|| {
                        a.brief
                            .as_ref()
                            .map(|b| b.text.clone())
                            .filter(|v| !v.is_empty())
                    }),
                ..Default::default()
            };
            inspect(s, i, &mut m, &flags, &mut writes, members.len());
            members.push(m);
        }
    }
    cache(&mut members, writes);
    let rollup = aggregate(&members, |m| &m.group);
    let mut scoped = BTreeMap::<_, Vec<_>>::new();
    for m in &members {
        scoped.entry(&m.project).or_default().push(m);
    }
    for (key, subset) in scoped {
        let project = projects
            .get_mut(key)
            .expect("every member belongs to an indexed project");
        project.rollup = aggregate(subset.iter().copied(), |m| &m.group);
        for m in &subset {
            project.by_agent.entry(m.agent.clone()).or_default();
        }
        for row in aggregate(subset, |m| &m.agent) {
            project
                .by_agent
                .entry(row.group.clone())
                .or_default()
                .push(row);
        }
    }
    Report {
        members,
        rollup,
        projects,
    }
}

fn aggregate<'a>(
    members: impl IntoIterator<Item = &'a Member>,
    key: fn(&Member) -> &String,
) -> Vec<Rollup> {
    let mut totals = BTreeMap::<_, BTreeSet<_>>::new();
    let mut sums = BTreeMap::new();
    for m in members {
        totals.entry(key(m)).or_default().insert(&m.session);
        for f in &m.findings {
            let (sum, sessions) = sums
                .entry((key(m), f.kind, &f.target))
                .or_insert_with(|| (f.clone(), BTreeSet::new()));
            if !sessions.is_empty() {
                sum.add(f);
            }
            sessions.insert(&m.session);
        }
    }
    let mut rows: Vec<_> = sums
        .into_iter()
        .map(|((group, _, _), (finding, ids))| Rollup {
            group: group.clone(),
            total: totals[group].len(),
            affected: ids.len(),
            finding,
        })
        .collect();
    rows.sort_by_key(|r| r.finding.rank());
    rows
}

// Compare equal-sized TTL portions by agent type. A later short write must
// never shorten a still-live hourly entry. Equal timestamps imply no order.
fn cache(members: &mut [Member], mut writes: Vec<Write>) {
    writes.sort();
    let mut live = BTreeMap::<_, (i64, &Write)>::new();
    for batch in writes.chunk_by(|a, b| a.ts == b.ts) {
        for w in batch {
            let m = &mut members[w.member];
            if let Some((expiry, prior)) = live.get(&(m.agent.clone(), w.size))
                && *expiry > w.ts
            {
                m.record(
                    Kind::Cache,
                    m.agent.clone(),
                    0,
                    w.size,
                    vec![src(&prior.line), src(&w.line)],
                    Occurrence::new(
                        Rule::Cache {
                            ttl_ms: prior.ttl,
                            gap_ms: w.ts - prior.ts,
                        },
                        [*prior, w]
                            .map(|x| Evidence {
                                agent: m.agent.clone(),
                                tool: String::new(),
                                at: At {
                                    line: x.line.clone(),
                                    ts: x.ts,
                                },
                            })
                            .into(),
                        None,
                    ),
                );
            }
        }
        for w in batch {
            let key = (members[w.member].agent.clone(), w.size);
            let until = w.ts + w.ttl;
            if live.get(&key).is_none_or(|v| v.0 < until) {
                live.insert(key, (until, w));
            }
        }
    }
}

fn inspect(
    s: &Session,
    i: usize,
    m: &mut Member,
    flags: &[detect::Flag],
    writes: &mut Vec<Write>,
    member: usize,
) {
    let a = &s.agents[i];
    let t = &a.transcript;
    let results: HashMap<_, _> = t
        .tool_results()
        .map(|r| (r.tool_use_id.as_str(), r))
        .collect();
    let mut waits = BTreeMap::<String, Traced<u64>>::new();
    let segments = attribution::segments_with_waits(s, i, |id, ms, start, end| {
        let row = waits
            .entry(id.to_owned())
            .or_insert_with(|| Traced::new(0, vec![]));
        row.value += ms as u64;
        row.sources.extend([src(start), src(end)]);
    });
    let time = attribution::time_split(&segments);
    let tokens = attribution::agent_tokens(s, i);
    let usage = tokens.value;
    let mut previous = None;
    let mut peak = 0;
    let mut calls = 0;
    let mut errors = 0;
    let mut call_lines = vec![];
    let mut handback = None;
    for r in t.responses().filter(|r| !a.copies.contains(&r.message_id)) {
        let at = r.counted_line();
        let u = r.usage;
        let read = u.cache_read;
        let mut lines = vec![src(&at.line)];
        let mut change = 0;
        if let Some((before, line)) = previous {
            change = i128::from(read) - i128::from(before);
            lines.insert(0, src(line));
        }
        m.measures
            .push(Traced::new(Fact::Context { read, change }, lines));
        previous = Some((read, &at.line));
        peak = peak.max(read);
        let hour = u.cache_write_1h.unwrap_or_default().min(u.cache_write);
        for (size, ttl) in [(u.cache_write - hour, 300_000), (hour, 3_600_000)] {
            if size > 0 {
                writes.push(Write {
                    ts: at.ts,
                    line: at.line.clone(),
                    member,
                    size,
                    ttl,
                });
            }
        }
        // Usage belongs to the whole response. Attribute it once to the first
        // failed tool, never once per parallel tool or per streaming fragment.
        let mut cost = Some(u.input + u.cache_read + u.cache_write + u.output);
        for tool in &r.tool_uses {
            calls += 1;
            call_lines.push(src(&tool.at.line));
            if let Some(n) = tool.handback_chars {
                *handback.get_or_insert(0) += n;
            }
            if let Some(mut wait) = waits.remove(&tool.id) {
                wait.sources.push(src(&tool.at.line));
                if let Some(res) = results.get(tool.id.as_str()) {
                    wait.sources.push(src(&res.at.line));
                }
                m.record(
                    Kind::Permission,
                    tool.name.clone(),
                    wait.value,
                    0,
                    wait.sources,
                    Occurrence::new(
                        Rule::Permission,
                        vec![call(s, i, tool)],
                        results.get(tool.id.as_str()).map(|r| r.at.clone()),
                    ),
                );
            }
            if let Some(res) = results.get(tool.id.as_str()) {
                let mut lines = vec![src(&tool.at.line), src(&res.at.line)];
                call_lines.push(src(&res.at.line));
                m.measures.push(Traced::new(
                    Fact::Result {
                        tool: tool.name.clone(),
                        chars: res.chars,
                    },
                    lines.clone(),
                ));
                if res.is_error {
                    errors += 1;
                    let shared = cost.is_none();
                    if tool.at.line != at.line {
                        lines.push(src(&at.line));
                    }
                    m.record(
                        Kind::Error,
                        tool.name.clone(),
                        (res.at.ts - tool.at.ts).max(0) as u64,
                        cost.take().unwrap_or_default(),
                        lines,
                        Occurrence::new(
                            Rule::Error { shared },
                            vec![call(s, i, tool)],
                            Some(res.at.clone()),
                        ),
                    );
                }
            }
        }
    }
    let mut repeated = BTreeMap::<_, Vec<_>>::new();
    for f in flags.iter().filter(|f| f.agent == i) {
        repeated.entry(&f.call.id).or_default().push(f);
    }
    for matches in repeated.values() {
        // Several children may supply the same evidence for one parent call.
        let f = matches[0];
        let kind = match f.kind {
            FlagKind::Rediscovery => Kind::Rediscovery,
            FlagKind::SiblingOverlap => Kind::Overlap,
            FlagKind::RepeatedWork => Kind::Repeated,
        };
        let mut lines: Vec<_> = matches
            .iter()
            .map(|flag| src(&flag.other_call.at.line))
            .collect();
        lines.push(src(&f.call.at.line));
        let ms = results.get(f.call.id.as_str()).map_or(0, |res| {
            lines.push(src(&res.at.line));
            (res.at.ts - f.call.at.ts).max(0) as u64
        });
        let rule = matched_rule(f, s);
        let mut points = Vec::new();
        for flag in matches {
            let owner = if matches!(rule, Rule::SamePrompt | Rule::SameDescription) {
                i
            } else {
                flag.other_agent
            };
            points.push(call(s, owner, &flag.other_call));
            let other = &s.agents[flag.other_agent];
            match rule {
                Rule::ParentLookup => {
                    if let Some(done) = other
                        .transcript
                        .tool_results()
                        .find(|r| r.tool_use_id == flag.other_call.id)
                    {
                        lines.push(src(&done.at.line));
                    }
                    if let Some(spawn) = &a.spawn {
                        lines.push(src(&spawn.tool_use.at.line));
                    }
                }
                Rule::SiblingCall | Rule::SiblingFile => {
                    for spawn in [a.spawn.as_ref(), other.spawn.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        lines.push(src(&spawn.tool_use.at.line));
                    }
                }
                Rule::AfterHandback | Rule::AfterResult => {
                    if let Some(h) = other.handbacks.iter().min_by_key(|h| h.at.ts) {
                        lines.push(src(&h.at.line));
                    } else if let Some(spawn) = &other.spawn
                        && let Some(result) = results.get(spawn.tool_use.id.as_str())
                    {
                        lines.push(src(&result.at.line));
                    }
                }
                _ => {}
            }
        }
        points.push(call(s, i, &f.call));
        let end = results.get(f.call.id.as_str()).map(|r| r.at.clone());
        let mut occurrence = Occurrence::new(rule, points, end);
        for flag in matches {
            let agent = if flag.kind == FlagKind::RepeatedWork {
                flag.other_agent
            } else {
                flag.agent
            };
            if agent != 0 && flag.agent != flag.other_agent {
                occurrence.delegations.push(DelegationLink {
                    agent,
                    call_id: flag.call.id.clone(),
                    other_id: flag.other_call.id.clone(),
                });
            }
        }
        m.record(
            kind,
            format!("{} {}", f.call.name, f.key),
            ms,
            0,
            lines,
            occurrence,
        );
    }
    m.compare(
        Ratio::CacheHit,
        usage.cache_read,
        usage.cache_read + usage.cache_write + usage.input,
        &tokens.sources,
    );
    m.compare(
        Ratio::WaitShare,
        time.value.waiting(attribution::WaitKind::Permission) as u64,
        time.value.wall_ms as u64,
        &time.sources,
    );
    m.compare(Ratio::ErrorShare, errors, calls, &call_lines);
    for f in flags.iter().filter(|f| f.agent == i) {
        call_lines.push(src(&f.other_call.at.line));
    }
    m.compare(
        Ratio::RepeatShare,
        repeated.len() as u64,
        calls,
        &call_lines,
    );
    if previous.is_some() {
        m.compare(Ratio::PeakShare, peak, 200_000, &tokens.sources);
    }
    let mut lines = tokens.sources;
    lines.extend(call_lines);
    m.compare(Ratio::TokensPerCall, usage.total(), calls, &lines);
    if i != 0 {
        // A synchronous child's final text can be present only on the parent's result.
        if handback.is_none()
            && let (Some(p), Some(spawn)) = (a.parent, &a.spawn)
            && let Some(result) = s.agents[p]
                .transcript
                .tool_results()
                .find(|v| v.tool_use_id == spawn.tool_use.id)
            && result.agent.as_ref().is_some_and(|l| !l.is_async)
        {
            handback = Some(result.chars);
            lines.push(src(&result.at.line));
        }
        if let Some(chars) = handback {
            m.compare(Ratio::HandbackPerToken, chars, usage.total(), &lines);
            m.measures.push(Traced::new(
                Fact::Delegation {
                    chars,
                    tokens: usage.total(),
                },
                lines,
            ));
        }
    }
    if !t.compactions.is_empty() {
        m.measures.push(Traced::new(
            Fact::Compactions(t.compactions.len()),
            t.compactions.iter().map(|at| src(&at.line)).collect(),
        ));
    }
    let mut children = Vec::new();
    for &child in &a.children {
        let c = &s.agents[child];
        if let Some(spawn) = &c.spawn
            && let Some(res) = results.get(spawn.tool_use.id.as_str())
            && res.agent.as_ref().is_some_and(|l| !l.is_async)
            && let Some((start, end)) = c.transcript.span()
        {
            let mut lines = vec![src(&spawn.tool_use.at.line), src(&res.at.line)];
            lines.extend(attribution::time_split(&attribution::segments(s, child)).sources);
            children.push((start, end, lines));
        }
    }
    children.sort_by_key(|x| x.0);
    // Keep independent serial stretches on either side of an overlap.
    let mut start = 0;
    for j in 1..=children.len() {
        if j < children.len() && children[j].0 >= children[j - 1].1 {
            continue;
        }
        let chain = &children[start..j];
        if chain.len() > 1 {
            let longest = chain.iter().map(|(a, b, _)| b - a).max().unwrap();
            let span = chain.last().unwrap().1 - chain[0].0;
            m.measures.push(Traced::new(
                Fact::SerialMs(span - longest),
                chain.iter().flat_map(|v| v.2.iter().cloned()).collect(),
            ));
        }
        start = j;
    }
}

#[cfg(test)]
mod tests;
