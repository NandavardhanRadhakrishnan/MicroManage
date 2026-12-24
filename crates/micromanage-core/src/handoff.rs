//! A message between an agent and its subagent: what the sender had in its
//! context when it sent it, and what the receiver did after it arrived.
//!
//! - **In the message (a hint):** a value appears in both the message and an
//!   item in the sender's context. The match is exact; that the message took
//!   the value from that item is a hint.
//! - **Found again (exact):** after the message arrived, and before the next
//!   one between the two agents, the receiver made a call with the same
//!   `call_key` as one the sender had finished before sending.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::Path;

use crate::context::Requests;
use crate::detect::{CallKey, FlagKind, call_key, detect};
use crate::lifetime::{ItemKind, build_with_contents};
use crate::lifetime_page::{LifetimePage, load_page, page_of};
use crate::references::{Place, Vocabulary, placed_texts, result_text, strings, text_values};
use crate::run::Session;
use crate::source::{LineRef, Source, SourceRole, Traced, read_line, read_lines};
use crate::time::Ts;
use crate::transcript::{Origin, Response, Transcript};

const SEND_TOOL: &str = "SendMessage";

/// Which message between a child and its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Which {
    Brief,
    /// The n-th, from 0.
    FollowUp(usize),
    /// The n-th, from 0.
    Handback(usize),
}

/// One message, found from the indexed session alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Handoff {
    pub which: Which,
    /// Indices into `Session::agents`.
    pub child: usize,
    pub sender: usize,
    pub receiver: usize,
    /// The receiver's line that holds the message. For a handback that never
    /// reached the parent, the child's call that sent it.
    pub at: LineRef,
    /// When the receiver got it.
    pub arrived_ts: Ts,
    /// The sender's step that sent it. `None` when it cannot be paired.
    pub sent: Option<usize>,
    /// When the sender sent it, or when it arrived if that is not known.
    sent_ts: Ts,
    /// The receiver's first step after it arrived. `None` when none followed.
    pub arrived: Option<usize>,
    /// The sender's call that sent it, when there is one.
    pub call: Option<LineRef>,
}

/// The steps of a transcript as `lifetime` counts them.
fn steps(t: &Transcript) -> Vec<&Response> {
    t.responses().filter(|r| r.model != "<synthetic>").collect()
}

fn step_of_call(steps: &[&Response], id: &str) -> Option<usize> {
    steps
        .iter()
        .position(|r| r.tool_uses.iter().any(|u| u.id == id))
}

/// The first step that starts after `line`.
fn step_after(steps: &[&Response], line: u32) -> Option<usize> {
    let i = steps.partition_point(|r| r.lines[0].line.line <= line);
    (i < steps.len()).then_some(i)
}

/// Every message between `child` and its parent: the brief, then the
/// follow-ups, then the handbacks, each in order. Empty for the main agent.
pub fn handoffs(session: &Session, child: usize) -> Vec<Handoff> {
    let Some(a) = session.agents.get(child) else {
        return Vec::new();
    };
    let (Some(parent), Some(spawn), Some(id)) = (a.parent, &a.spawn, &a.agent_id) else {
        return Vec::new();
    };
    let p = &session.agents[parent];
    let (ps, cs) = (steps(&p.transcript), steps(&a.transcript));
    let mut out = Vec::new();
    let to_child = |which, at: &crate::transcript::At, sent, sent_ts, call| Handoff {
        which,
        child,
        sender: parent,
        receiver: child,
        at: at.line.clone(),
        arrived_ts: at.ts,
        sent,
        sent_ts,
        arrived: step_after(&cs, at.line.line),
        call,
    };
    if let Some(b) = &a.brief {
        let u = &spawn.tool_use;
        let sent = step_of_call(&ps, &u.id);
        out.push(to_child(
            Which::Brief,
            &b.at,
            sent,
            u.at.ts,
            Some(u.at.line.clone()),
        ));
    }
    let sends: Vec<_> = p
        .transcript
        .tool_uses()
        .filter(|u| u.name == SEND_TOOL && u.input_str("to") == Some(id.as_str()))
        .collect();
    for (n, m) in a.coordinator_messages.iter().enumerate() {
        // Paired by order, and only when the text is the call's.
        let call = sends
            .get(n)
            .filter(|u| u.input_str("message").is_some_and(|t| m.text.contains(t)));
        out.push(to_child(
            Which::FollowUp(n),
            &m.at,
            call.and_then(|u| step_of_call(&ps, &u.id)),
            call.map_or(m.at.ts, |u| u.at.ts),
            call.map(|u| u.at.line.clone()),
        ));
    }
    let notices: Vec<_> = p
        .transcript
        .user_messages()
        .filter(|u| matches!(&u.origin, Origin::TaskNotification { task_id: Some(t) } if t == id))
        .collect();
    let to_parent = |n, at: &crate::transcript::At, sent, sent_ts, call| Handoff {
        which: Which::Handback(n),
        child,
        sender: child,
        receiver: parent,
        at: at.line.clone(),
        arrived_ts: at.ts,
        sent,
        sent_ts,
        arrived: step_after(&ps, at.line.line),
        call,
    };
    let last = cs.len().checked_sub(1);
    let result = p
        .transcript
        .tool_results()
        .find(|r| r.tool_use_id == spawn.tool_use.id);
    // An agent whose call's result only says it started runs in the
    // background, even if the call did not ask for that.
    let background = spawn.background
        || result
            .and_then(|r| r.agent.as_ref())
            .is_some_and(|l| l.is_async);
    // What the parent got from the child, in order: the Agent call's result
    // when the child ran in the foreground, then each task notification.
    let mut receipts: Vec<&crate::transcript::At> = notices.iter().map(|u| &u.at).collect();
    if let Some(r) = result.filter(|_| !background) {
        receipts.push(&r.at);
    }
    receipts.sort_by_key(|at| at.line.line);
    // Handbacks that arrived as their own text, in another session's message.
    let reports: Vec<_> = p
        .transcript
        .user_messages()
        .filter_map(|u| match &u.origin {
            Origin::Peer { report: Some(r) } => Some((u, r.as_str())),
            _ => None,
        })
        .collect();
    let mut taken = vec![false; reports.len()];
    if !a.handbacks.is_empty() {
        // A call whose text arrived takes the first such message after it.
        // Any other call takes the next receipt that came after it. One that
        // came before, such as the result of an agent moved to the
        // background, is not a handback. A call with none left still hands
        // back, with its arrival unknown.
        let mut next = 0;
        for (n, u) in a.handbacks.iter().enumerate() {
            let sent = step_of_call(&cs, &u.id);
            let call = Some(u.at.line.clone());
            let text = u.input_str("message").unwrap_or_default();
            let report = reports.iter().enumerate().position(|(k, (m, r))| {
                !taken[k] && m.at.ts >= u.at.ts && (*r == text || r.trim() == text.trim())
            });
            if let Some(k) = report {
                taken[k] = true;
                out.push(to_parent(n, &reports[k].0.at, sent, u.at.ts, call));
                continue;
            }
            let found = receipts[next..].iter().position(|at| at.ts >= u.at.ts);
            match found.map(|i| next + i) {
                Some(i) => {
                    next = i + 1;
                    out.push(to_parent(n, receipts[i], sent, u.at.ts, call));
                }
                None => {
                    next = receipts.len();
                    out.push(Handoff {
                        which: Which::Handback(n),
                        child,
                        sender: child,
                        receiver: parent,
                        at: u.at.line.clone(),
                        arrived_ts: u.at.ts,
                        sent,
                        sent_ts: u.at.ts,
                        arrived: None,
                        call,
                    });
                }
            }
        }
    } else if background {
        if let Some(notice) = notices.first().filter(|_| a.finished) {
            out.push(to_parent(0, &notice.at, last, notice.at.ts, None));
        }
    } else if let Some(r) = result {
        out.push(to_parent(0, &r.at, last, r.at.ts, None));
    }
    out
}

/// Where a shared value is in a sender's item.
#[derive(Debug, Clone, PartialEq)]
pub enum Where {
    /// In the input of the item's call, made at this step.
    Call {
        step: usize,
    },
    Line(u32),
    Field(String),
    /// Somewhere in an item that is not one text.
    Item,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Holder {
    /// An index into the sender's `LifetimePage::rows`.
    pub row: usize,
    pub place: Where,
}

/// A value of the message that is also in the sender's context.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared {
    pub value: String,
    /// Every place in the message text, in bytes, in order.
    pub ranges: Vec<Range<usize>>,
    /// The message's lines that hold it, from 1.
    pub lines: Vec<u32>,
    /// The sender's items that hold it, newest first.
    pub holders: Vec<Holder>,
    /// The receiver's steps whose calls named it, until the next message.
    pub used: Vec<usize>,
    /// The receiver's rows of those calls, each once, in order.
    pub used_rows: Vec<usize>,
    /// The lines of those calls.
    pub used_sources: Vec<Source>,
    /// The holders' lines and the calls that named it.
    pub sources: Vec<Source>,
}

/// How many of the newest holders a value links. A value such as a directory
/// can be in dozens of items.
pub const LINKED_HOLDERS: usize = 2;

/// A value that the sender had in an item, passed on in the message, and
/// the receiver then named in a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    /// An index into the sender's `LifetimePage::rows`.
    pub sender_row: usize,
    /// An index into the receiver's `LifetimePage::rows`.
    pub receiver_row: usize,
    /// An index into `HandoffView::shared`.
    pub value: usize,
}

/// From each of a value's newest holders to each row that used it.
fn pass_links(shared: &[Shared]) -> Vec<Pass> {
    let mut out = Vec::new();
    for (value, s) in shared.iter().enumerate() {
        for x in s.holders.iter().take(LINKED_HOLDERS) {
            for &receiver_row in &s.used_rows {
                let l = Pass {
                    sender_row: x.row,
                    receiver_row,
                    value,
                };
                if !out.contains(&l) {
                    out.push(l);
                }
            }
        }
    }
    out
}

/// A call the receiver made again.
#[derive(Debug, Clone, PartialEq)]
pub struct Again {
    pub key: CallKey,
    /// The sender's newest call with the key before sending.
    pub sender_step: usize,
    /// The row of that call's result. `None` when its step was not recorded.
    pub sender_row: Option<usize>,
    /// How many times the sender made the call before sending.
    pub times: Traced<usize>,
    pub receiver_step: usize,
    pub receiver_row: Option<usize>,
    /// The characters of the receiver's result.
    pub chars: Traced<u64>,
    /// A detector's flag on this pair of calls.
    pub flag: Option<FlagKind>,
    /// Both calls' lines, the receiver's first.
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SenderRow {
    Item(usize),
    /// Items between linked ones, folded.
    Fold {
        count: usize,
        chars: Traced<u64>,
    },
}

/// One handoff with both agents' pages.
pub struct HandoffView {
    pub handoff: Handoff,
    pub sender: LifetimePage,
    pub receiver: LifetimePage,
    /// The message as the receiver got it.
    pub text: String,
    pub chars: Traced<u64>,
    /// The receiver's row that holds the message.
    pub message_row: Option<usize>,
    /// The sender's rows in the context of the step that sent it, in prompt
    /// order. `None` when that step was not recorded.
    pub context: Option<Vec<usize>>,
    /// Only values with at least one holder, in order of first appearance.
    pub shared: Vec<Shared>,
    /// In the receiver's order.
    pub again: Vec<Again>,
    /// The sender's rows that a line starts from.
    linked: BTreeSet<usize>,
}

fn counted(at: &LineRef) -> Source {
    Source {
        at: at.clone(),
        role: SourceRole::Counted,
    }
}

/// The row whose lines include `at`.
fn row_with_line(page: &LifetimePage, at: &LineRef) -> Option<usize> {
    let has = |r: usize| {
        page.rows[r].sources.iter().any(|s| s.at == *at)
            || page.life.items.get(r).and_then(|i| i.message.as_ref()) == Some(at)
    };
    (0..page.rows.len()).find(|&r| has(r))
}

/// The row of a call's result.
fn result_row(page: &LifetimePage, session: &Session, agent: usize, id: &str) -> Option<usize> {
    let by_item = page.life.items.iter().position(
        |i| matches!(&i.kind, ItemKind::ToolResult { tool_use_id, .. } if tool_use_id == id),
    );
    by_item.or_else(|| {
        let r = session.agents[agent]
            .transcript
            .tool_results()
            .find(|r| r.tool_use_id == id)?;
        row_with_line(page, &r.at.line)
    })
}

/// The message's text, read again for a foreground handback, whose result
/// text the index does not keep. A handback that came in another session's
/// message is its report, without the text Claude Code wraps it in.
fn message_text(session: &Session, h: &Handoff) -> std::io::Result<String> {
    let r = &session.agents[h.receiver];
    if let Some(u) = r.transcript.user_messages().find(|u| u.at.line == h.at) {
        return Ok(match &u.origin {
            Origin::Peer { report: Some(text) } => text.clone(),
            _ => u.text.clone(),
        });
    }
    let Some(line) = read_line(Path::new(&*h.at.file), h.at.line)? else {
        return Ok(String::new());
    };
    let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
    let blocks = v["message"]["content"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let text = blocks
        .iter()
        .find(|b| b["type"] == "tool_result")
        .map(|b| result_text(&b["content"]).into_owned());
    // A handback that never arrived: what the call sent.
    let sent = || {
        let call = blocks.iter().find(|b| b["type"] == "tool_use")?;
        Some(call["input"]["message"].as_str()?.to_string())
    };
    Ok(text.or_else(sent).unwrap_or_default())
}

/// Reads both agents' files again.
pub fn load(session: &Session, h: &Handoff) -> std::io::Result<HandoffView> {
    let st = &session.agents[h.sender].transcript;
    let lines = read_lines(Path::new(&*st.file))?;
    let requests = Requests::read(st.file.clone(), &lines);
    let (life, contents) = build_with_contents(st, &requests);
    let receiver = load_page(session, h.receiver)?;
    let text = message_text(session, h)?;

    // The message's values, each once.
    let mut vocabulary = Vocabulary::default();
    let mut shared: Vec<Shared> = Vec::new();
    for (value, line, range) in text_values(&text) {
        let id = vocabulary.add(&value) as usize;
        if id == shared.len() {
            shared.push(Shared {
                value,
                ranges: Vec::new(),
                lines: Vec::new(),
                holders: Vec::new(),
                used: Vec::new(),
                used_rows: Vec::new(),
                used_sources: Vec::new(),
                sources: Vec::new(),
            });
        }
        let s = &mut shared[id];
        s.ranges.push(range);
        if s.lines.last() != Some(&line) {
            s.lines.push(line);
        }
    }

    let context = h
        .sent
        .and_then(|s| life.steps.get(s))
        .and_then(|s| s.context.as_ref().ok())
        .map(|c| c.items.clone());
    let calls: HashMap<&str, (usize, &serde_json::Value)> = life
        .steps
        .iter()
        .enumerate()
        .flat_map(|(s, step)| {
            step.tool_uses
                .iter()
                .map(move |u| (u.id.as_str(), (s, &u.input)))
        })
        .collect();
    for &row in context.iter().flatten() {
        let item = &life.items[row];
        let mut texts: Vec<(Where, String)> = Vec::new();
        if let ItemKind::ToolResult { tool_use_id, .. } = &item.kind
            && let Some(&(step, input)) = calls.get(tool_use_id.as_str())
        {
            texts.extend(
                strings(input)
                    .into_iter()
                    .map(|s| (Where::Call { step }, s)),
            );
        }
        let placed = placed_texts(&item.kind, contents[row]);
        texts.extend(placed.into_iter().map(|(place, s)| {
            let place = match place {
                Some(Place::Line(n)) => Where::Line(n),
                Some(Place::Field(f)) => Where::Field(f),
                None => Where::Item,
            };
            (place, s)
        }));
        let mut seen = BTreeSet::new();
        for (place, t) in &texts {
            for id in vocabulary.find(t) {
                if seen.insert(id) {
                    shared[id as usize].holders.push(Holder {
                        row,
                        place: place.clone(),
                    });
                }
            }
        }
    }

    // Until the next message between the two that reaches the receiver.
    let next = handoffs(session, h.child)
        .into_iter()
        .filter(|o| o.receiver == h.receiver && o.at.file == h.at.file && o.at.line > h.at.line)
        .map(|o| o.at.line)
        .min();
    let rsteps = &receiver.life.steps;
    let window: Vec<usize> = match h.arrived {
        Some(a) => (a..rsteps.len())
            .take_while(|&s| next.is_none_or(|n| rsteps[s].start.line.line < n))
            .collect(),
        None => Vec::new(),
    };
    for &s in &window {
        for u in &rsteps[s].tool_uses {
            let row = result_row(&receiver, session, h.receiver, &u.id);
            for id in vocabulary.find_all(&strings(&u.input)) {
                let v = &mut shared[id as usize];
                if v.used.last() != Some(&s) {
                    v.used.push(s);
                }
                if let Some(r) = row.filter(|r| !v.used_rows.contains(r)) {
                    v.used_rows.push(r);
                }
                v.sources.push(counted(&u.at.line));
                v.used_sources.push(counted(&u.at.line));
            }
        }
    }

    let sender = page_of(session, h.sender, life);
    for s in &mut shared {
        s.holders
            .sort_by_key(|x| (Reverse(sender.rows[x.row].first), Reverse(x.row)));
        let mut lines: Vec<Source> = Vec::new();
        for x in &s.holders {
            lines.extend(sender.rows[x.row].sources.iter().cloned());
        }
        lines.append(&mut s.sources);
        s.sources = lines;
    }
    // A value counts when the sender held it or the receiver used it.
    shared.retain(|s| !s.holders.is_empty() || !s.used.is_empty());

    let again = found_again(session, h, &sender, &receiver, &window);
    let mut linked: BTreeSet<usize> = pass_links(&shared).iter().map(|l| l.sender_row).collect();
    linked.extend(again.iter().filter_map(|a| a.sender_row));
    let chars = Traced::new(text.chars().count() as u64, vec![counted(&h.at)]);
    Ok(HandoffView {
        message_row: row_with_line(&receiver, &h.at),
        handoff: h.clone(),
        sender,
        receiver,
        text,
        chars,
        context,
        shared,
        again,
        linked,
    })
}

fn found_again(
    session: &Session,
    h: &Handoff,
    sender: &LifetimePage,
    receiver: &LifetimePage,
    window: &[usize],
) -> Vec<Again> {
    let st = &session.agents[h.sender].transcript;
    let done: HashMap<&str, &crate::transcript::ToolResult> = st
        .tool_results()
        .map(|r| (r.tool_use_id.as_str(), r))
        .collect();
    let ssteps = steps(st);
    // The sender's finished calls before sending, oldest first, by key.
    let mut before: HashMap<CallKey, Vec<&crate::transcript::ToolUse>> = HashMap::new();
    for u in st.tool_uses() {
        if done.get(u.id.as_str()).is_some_and(|r| r.at.ts < h.sent_ts)
            && let Some(k) = call_key(u)
        {
            before.entry(k).or_default().push(u);
        }
    }
    let flags = detect(session);
    let rt = &session.agents[h.receiver].transcript;
    let results: HashMap<&str, &crate::transcript::ToolResult> = rt
        .tool_results()
        .map(|r| (r.tool_use_id.as_str(), r))
        .collect();
    let mut out = Vec::new();
    for &s in window {
        for u in &receiver.life.steps[s].tool_uses {
            let Some(k) = call_key(u) else { continue };
            let Some(theirs) = before.get(&k) else {
                continue;
            };
            let Some(last) = theirs.last() else { continue };
            let Some(sender_step) = step_of_call(&ssteps, &last.id) else {
                continue;
            };
            let flag = flags
                .iter()
                .find(|f| {
                    f.call.id == u.id
                        && f.other_agent == h.sender
                        && matches!(f.kind, FlagKind::Rediscovery | FlagKind::RepeatedWork)
                })
                .map(|f| f.kind);
            let result = results.get(u.id.as_str());
            let chars = result.map_or(Traced::new(0, Vec::new()), |r| {
                Traced::new(r.chars, vec![counted(&r.at.line)])
            });
            out.push(Again {
                times: Traced::new(
                    theirs.len(),
                    theirs.iter().map(|t| counted(&t.at.line)).collect(),
                ),
                sender_row: result_row(sender, session, h.sender, &last.id),
                receiver_row: result_row(receiver, session, h.receiver, &u.id),
                sender_step,
                receiver_step: s,
                chars,
                flag,
                sources: vec![counted(&u.at.line), counted(&last.at.line)],
                key: k,
            });
        }
    }
    out
}

impl HandoffView {
    /// The rows of the sender's side: every row in the context, or with `all`
    /// false only the linked ones, with the others between them folded.
    /// Without a recorded context, the rows that arrived by the step that sent.
    pub fn sender_rows(&self, all: bool, by_size: bool) -> Vec<SenderRow> {
        let mut rows: Vec<usize> = match (&self.context, self.handoff.sent) {
            (Some(c), _) => c.clone(),
            (None, Some(sent)) => (0..self.sender.rows.len())
                .filter(|&r| self.sender.rows[r].first <= sent)
                .collect(),
            (None, None) => Vec::new(),
        };
        if by_size {
            rows.sort_by_key(|&r| Reverse(self.sender.rows[r].chars));
        }
        if all {
            return rows.into_iter().map(SenderRow::Item).collect();
        }
        let mut out = Vec::new();
        for r in rows {
            if self.linked.contains(&r) {
                out.push(SenderRow::Item(r));
                continue;
            }
            let row = &self.sender.rows[r];
            if let Some(SenderRow::Fold { count, chars }) = out.last_mut() {
                *count += 1;
                chars.value += row.chars;
                chars.sources.extend(row.sources.iter().cloned());
            } else {
                out.push(SenderRow::Fold {
                    count: 1,
                    chars: Traced::new(row.chars, row.sources.clone()),
                });
            }
        }
        out
    }

    /// Whether a line starts from the sender's row.
    pub fn is_linked(&self, row: usize) -> bool {
        self.linked.contains(&row)
    }

    /// How many linked rows there are.
    pub fn linked_count(&self) -> usize {
        self.linked.len()
    }

    /// The shared values the sender's row holds, as indices into `shared`.
    pub fn values_of(&self, row: usize) -> Vec<usize> {
        let holds = |s: &Shared| s.holders.iter().any(|x| x.row == row);
        (0..self.shared.len())
            .filter(|&i| holds(&self.shared[i]))
            .collect()
    }

    /// Each line: a value from the sender's item to the receiver's row that
    /// used it.
    pub fn links(&self) -> Vec<Pass> {
        pass_links(&self.shared)
    }

    /// The values that go from the sender's row to a later use.
    pub fn passed_from(&self, row: usize) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for l in self.links().into_iter().filter(|l| l.sender_row == row) {
            if !out.contains(&l.value) {
                out.push(l.value);
            }
        }
        out
    }

    /// The values that reach the receiver's row from one of the sender's.
    pub fn passed_to(&self, row: usize) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for l in self.links().into_iter().filter(|l| l.receiver_row == row) {
            if !out.contains(&l.value) {
                out.push(l.value);
            }
        }
        out
    }

    /// How many values both came from the sender's items and were used.
    pub fn passed_count(&self) -> usize {
        self.shared
            .iter()
            .filter(|s| !s.holders.is_empty() && !s.used_rows.is_empty())
            .count()
    }

    /// The characters the receiver read again.
    pub fn again_chars(&self) -> Traced<u64> {
        let mut t = Traced::new(0, Vec::new());
        for a in &self.again {
            t.value += a.chars.value;
            t.sources.extend(a.chars.sources.iter().cloned());
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use crate::lifetime_page::Name;

    fn session(id: &str) -> Session {
        let folder = if id.starts_with("l-") {
            "tests/fixtures/claude/lifetime/projects"
        } else {
            "tests/fixtures/claude/projects"
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
        let mut index = Index::open_in_memory().unwrap();
        index.update(&root, &Default::default(), &|_| {}).unwrap();
        index.session(id).unwrap().unwrap()
    }

    fn view(s: &Session, which: Which) -> HandoffView {
        let h = handoffs(s, 1)
            .into_iter()
            .find(|h| h.which == which)
            .unwrap();
        load(s, &h).unwrap()
    }

    fn name(p: &LifetimePage, row: usize) -> String {
        match &p.rows[row].name {
            Name::Call { tool, target } => format!("{tool} {target}"),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn a_background_child_has_every_kind_of_message() {
        let s = session("l-handoff");
        let all = handoffs(&s, 1);
        let which: Vec<_> = all.iter().map(|h| h.which).collect();
        assert_eq!(
            which,
            [
                Which::Brief,
                Which::FollowUp(0),
                Which::Handback(0),
                Which::Handback(1)
            ]
        );
        let sent: Vec<_> = all.iter().map(|h| h.sent).collect();
        // h3 spawns, h5 sends; k3 and k6 hand back.
        assert_eq!(sent, [Some(2), Some(4), Some(2), Some(5)]);
        let arrived: Vec<_> = all.iter().map(|h| h.arrived).collect();
        // k1 reads the brief, k5 the follow-up; h5 and h7 the handbacks.
        assert_eq!(arrived, [Some(0), Some(4), Some(4), Some(6)]);
        assert_eq!((all[0].sender, all[0].receiver), (0, 1));
        assert_eq!((all[2].sender, all[2].receiver), (1, 0));
        assert!(handoffs(&s, 0).is_empty());
    }

    #[test]
    fn a_foreground_childs_handbacks_reach_the_parent_in_turn() {
        let s = session("l-foreground");
        let all = handoffs(&s, 1);
        let which: Vec<_> = all.iter().map(|h| h.which).collect();
        assert_eq!(
            which,
            [
                Which::Brief,
                Which::FollowUp(0),
                Which::Handback(0),
                Which::Handback(1),
                Which::Handback(2)
            ]
        );
        let parent = &s.agents[0].transcript;
        let result = parent.tool_results().find(|r| r.agent.is_some()).unwrap();
        let notice = parent
            .user_messages()
            .find(|u| matches!(u.origin, Origin::TaskNotification { .. }))
            .unwrap();
        // j2 is answered by the Agent call's result, j5 by the notification,
        // and j7 by nothing.
        assert_eq!(all[2].at, result.at.line);
        assert_eq!(all[3].at, notice.at.line);
        let sent: Vec<_> = all[2..].iter().map(|h| h.sent).collect();
        assert_eq!(sent, [Some(1), Some(4), Some(6)]);
        let arrived: Vec<_> = all[2..].iter().map(|h| h.arrived).collect();
        // f3 follows the result, f5 the notification.
        assert_eq!(arrived, [Some(2), Some(4), None]);
    }

    #[test]
    fn a_handback_that_never_arrived_shows_what_it_sent() {
        let s = session("l-foreground");
        let v = view(&s, Which::Handback(2));
        assert_eq!(v.text, "Nothing else to apply to");
        assert_eq!(v.message_row, None);
        assert_eq!(v.handoff.at, s.agents[1].handbacks[2].at.line);
    }

    #[test]
    fn a_handback_links_its_values_from_the_sender_to_their_use() {
        let s = session("l-handoff");
        let h = handoffs(&s, 1)
            .into_iter()
            .find(|h| h.which == Which::Handback(1))
            .unwrap();
        let v = load(&s, &h).unwrap();
        let i = v
            .shared
            .iter()
            .position(|x| x.value == "src/api/handler.rs")
            .unwrap();
        let x = &v.shared[i];
        assert_eq!(x.used_rows.len(), 1);
        let row = x.used_rows[0];
        // Each line starts at an item of the sender's that held the value.
        let links = v.links();
        assert!(!links.is_empty());
        for l in &links {
            assert_eq!((l.receiver_row, l.value), (row, i));
            assert!(x.holders.iter().any(|h| h.row == l.sender_row));
            assert!(v.is_linked(l.sender_row));
            assert_eq!(v.passed_from(l.sender_row), [i]);
        }
        assert_eq!(v.passed_to(row), [i]);
        assert_eq!(v.passed_count(), 1);
        assert!(v.message_row.is_some_and(|m| m < row));
        // The row is the receiver's later call, and its line is traced.
        let call = &v.receiver.rows[row];
        assert!(call.first >= h.arrived.unwrap());
        assert!(!x.used_sources.is_empty());
        // A value the sender held but the receiver never used links nowhere.
        assert!(v.shared.iter().any(|x| x.used_rows.is_empty()));
    }

    #[test]
    fn a_handback_in_another_sessions_message_is_its_report() {
        let s = session("l-peer");
        let peers: Vec<_> = s.agents[0]
            .transcript
            .user_messages()
            .filter(|u| matches!(u.origin, Origin::Peer { .. }))
            .collect();
        assert_eq!(peers.len(), 3);
        let all = handoffs(&s, 1);
        let which: Vec<_> = all.iter().map(|h| h.which).collect();
        assert_eq!(
            which,
            [Which::Brief, Which::Handback(0), Which::Handback(1)]
        );
        // The Agent call's result only says the agent started, so the
        // handbacks are the first and the third message; the second is none.
        assert_eq!(all[1].at, peers[0].at.line);
        assert_eq!(all[2].at, peers[2].at.line);
        let v = load(&s, &all[2]).unwrap();
        assert_eq!(
            v.text,
            "Globex: stopped at review\nresume: cv/globex_2026.pdf"
        );
        let row = v.message_row.expect("the handback's row");
        assert_eq!(
            v.receiver.rows[row].name,
            crate::lifetime_page::Name::Handback { from: 1 }
        );
    }

    #[test]
    fn a_brief_with_a_line_break_added_is_still_the_brief() {
        let s = session("l-foreground");
        let v = view(&s, Which::Brief);
        let row = v.message_row.expect("the brief's row");
        let item = &v.receiver.life.items[row];
        assert!(matches!(item.kind, crate::lifetime::ItemKind::Message(_)));
        assert_eq!(item.chars, v.chars.value + 1);
    }

    #[test]
    fn a_foreground_child_hands_back_with_its_result() {
        let s = session("s-worktree");
        let all = handoffs(&s, 1);
        let which: Vec<_> = all.iter().map(|h| h.which).collect();
        assert_eq!(which, [Which::Brief, Which::Handback(0)]);
        let v = load(&s, &all[1]).unwrap();
        assert_eq!(v.text, "Branch looks good.");
        // An older run: nothing recorded, so nothing to trace values to.
        assert_eq!(v.context, None);
        assert!(v.shared.is_empty());
    }

    #[test]
    fn a_follow_up_pairs_only_with_its_own_text() {
        let s = session("s-background");
        let all = handoffs(&s, 1);
        let f = all.iter().find(|h| h.which == Which::FollowUp(0)).unwrap();
        assert!(f.sent.is_some() && f.call.is_some());
        let mut changed = s.clone();
        changed.agents[1].coordinator_messages[0].text = "Something else".into();
        let all = handoffs(&changed, 1);
        let f = all.iter().find(|h| h.which == Which::FollowUp(0)).unwrap();
        assert_eq!((f.sent, f.call.as_ref()), (None, None));
    }

    #[test]
    fn the_brief_shares_values_with_the_parents_context() {
        let s = session("l-handoff");
        let v = view(&s, Which::Brief);
        let values: Vec<&str> = v.shared.iter().map(|x| x.value.as_str()).collect();
        assert_eq!(
            values,
            [
                "src/limits.rs",
                "src/api/handler.rs",
                "burst_limit",
                "RATE_MAX"
            ]
        );
        let holders = |value: &str| -> Vec<(String, Where)> {
            let s = v.shared.iter().find(|x| x.value == value).unwrap();
            let named = s
                .holders
                .iter()
                .map(|x| (name(&v.sender, x.row), x.place.clone()));
            named.collect()
        };
        // Newest first. The Read's path is in its call.
        let l = holders("src/limits.rs");
        assert!(l[0].0.starts_with("Grep"));
        assert_eq!(l[0].1, Where::Line(1));
        assert_eq!(
            l[1],
            ("Read src/limits.rs".to_string(), Where::Call { step: 0 })
        );
        let h = holders("src/api/handler.rs");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].1, Where::Line(2));
        assert_eq!(
            holders("RATE_MAX"),
            [("Read src/limits.rs".to_string(), Where::Line(2))]
        );
        let b = holders("burst_limit");
        assert!(b[0].0.starts_with("Grep"));
        assert_eq!(b[0].1, Where::Call { step: 1 });
        assert_eq!(b[1], ("Read src/limits.rs".to_string(), Where::Line(1)));
        let s = &v.shared[0];
        assert_eq!(s.lines, [1]);
        assert_eq!(&v.text[s.ranges[0].clone()], "src/limits.rs");
        // The child read it at its first step, and named it in its handback.
        assert_eq!(s.used, [0, 2]);
        assert_eq!(
            v.message_row.map(|r| v.receiver.rows[r].name.clone()),
            Some(Name::Brief { from: 0 })
        );
    }

    #[test]
    fn the_child_found_again_what_the_parent_had() {
        let s = session("l-handoff");
        let v = view(&s, Which::Brief);
        let again: Vec<_> = v
            .again
            .iter()
            .map(|a| (a.key.tool.as_str(), a.sender_step, a.receiver_step, a.flag))
            .collect();
        // The follow-up's Read of handler.rs is after the next message.
        assert_eq!(
            again,
            [
                ("Read", 0, 0, Some(FlagKind::Rediscovery)),
                ("Grep", 1, 1, Some(FlagKind::Rediscovery)),
            ]
        );
        let a = &v.again[0];
        assert_eq!(a.times.value, 1);
        assert_eq!(name(&v.sender, a.sender_row.unwrap()), "Read src/limits.rs");
        assert_eq!(
            name(&v.receiver, a.receiver_row.unwrap()),
            "Read src/limits.rs"
        );
        let limits = "fn burst_limit() {\nRATE_MAX = 4096\n}".chars().count() as u64;
        assert_eq!(a.chars.value, limits);
        let callers = "src/limits.rs\nsrc/api/handler.rs".chars().count() as u64;
        assert_eq!(v.again_chars().value, limits + callers);
    }

    #[test]
    fn the_parent_repeated_the_childs_read_after_its_handback() {
        let s = session("l-handoff");
        let v = view(&s, Which::Handback(1));
        let again: Vec<_> = v
            .again
            .iter()
            .map(|a| {
                (
                    a.key.target.as_str(),
                    a.sender_step,
                    a.receiver_step,
                    a.flag,
                )
            })
            .collect();
        assert_eq!(
            again,
            [("src/api/handler.rs", 4, 6, Some(FlagKind::RepeatedWork))]
        );
        // The first handback's window ends where the second arrives.
        assert!(view(&s, Which::Handback(0)).again.is_empty());
    }

    #[test]
    fn folds_keep_the_order_of_what_is_not_linked() {
        let s = session("l-handoff");
        let v = view(&s, Which::Brief);
        let all = v.sender_rows(true, false);
        assert_eq!(all.len(), v.context.as_ref().unwrap().len());
        let linked = v.sender_rows(false, false);
        let items = linked
            .iter()
            .filter(|r| matches!(r, SenderRow::Item(_)))
            .count();
        assert_eq!(items, v.linked_count());
        let folded: usize = linked
            .iter()
            .map(|r| match r {
                SenderRow::Fold { count, .. } => *count,
                SenderRow::Item(_) => 0,
            })
            .sum();
        assert_eq!(items + folded, all.len());
        // No two folds in a row.
        assert!(
            linked
                .windows(2)
                .all(|w| !matches!(w, [SenderRow::Fold { .. }, SenderRow::Fold { .. }]))
        );
        let total: u64 = all
            .iter()
            .map(|r| match r {
                SenderRow::Item(r) => v.sender.rows[*r].chars,
                SenderRow::Fold { .. } => 0,
            })
            .sum();
        let shown: u64 = linked
            .iter()
            .map(|r| match r {
                SenderRow::Item(r) => v.sender.rows[*r].chars,
                SenderRow::Fold { chars, .. } => chars.value,
            })
            .sum();
        assert_eq!(total, shown);
    }

    #[test]
    fn the_same_input_gives_the_same_view() {
        let s = session("l-handoff");
        let (a, b) = (view(&s, Which::Brief), view(&s, Which::Brief));
        assert_eq!((a.shared, a.again), (b.shared, b.again));
    }
}
