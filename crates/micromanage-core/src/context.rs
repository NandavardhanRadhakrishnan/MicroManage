//! Rebuild recorded requests on demand from one transcript.

use crate::source::LineRef;
use serde_json::Value;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

pub fn message_hash(message: &Value) -> String {
    let mut sorted = message.clone();
    sorted.sort_all_objects();
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(sorted.to_string()) {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    User,
    Assistant,
    System,
}

/// One content block and the line it was read from (the blob's line for a blob).
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub value: serde_json::Value,
    pub at: LineRef,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub hash: String,
    pub role: Role,
    /// String content becomes one text block.
    pub blocks: Vec<Block>,
    /// Assistant messages only: the response that produced it.
    pub message_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub hash: String,
    pub system: Vec<Value>,
    pub tools: Vec<Value>,
    pub at: LineRef,
}

/// The last cache marker inside the messages.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub message: usize,
    pub block: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: String,
    pub at: LineRef,
    pub messages: Vec<Arc<Message>>,
    pub shape: Arc<Shape>,
    pub marker: Option<Marker>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NotRecorded {
    /// The response names no request.
    NoReference,
    /// The request it names, or one that request builds on, is missing.
    NoRequest,
    NoMessage {
        hash: String,
    },
    NoShape,
    /// A request line lacks a field this code relies on.
    UnknownFormat {
        line: LineRef,
        reason: String,
    },
}

#[derive(Debug, Default, PartialEq)]
pub struct Requests {
    refs: HashMap<String, String>,
    by_id: HashMap<String, Result<Request, NotRecorded>>,
    /// message.id -> the response's own text blocks
    texts: HashMap<String, Vec<Block>>,
}

#[derive(Default)]
struct Catalog {
    shapes: HashMap<String, Arc<Shape>>,
    blobs: HashMap<String, Arc<Message>>,
    candidates: HashMap<String, Vec<Arc<Message>>>,
    calls: HashMap<String, String>,
    texts: HashMap<String, String>,
}

fn blocks(content: &Value, at: &LineRef) -> Option<Vec<Block>> {
    let values = match content {
        Value::Array(a) => a.clone(),
        Value::String(s) => vec![json!({"type":"text","text":s})],
        _ => return None,
    };
    Some(
        values
            .into_iter()
            .map(|value| Block {
                value,
                at: at.clone(),
            })
            .collect(),
    )
}

fn joined(parts: &[Block]) -> String {
    parts
        .iter()
        .filter_map(|b| b.value["text"].as_str())
        .collect()
}
impl Catalog {
    fn candidate(&mut self, parts: &[Block], id: Option<&str>, raw: Option<&str>) {
        let (role, label) = if id.is_some() {
            (Role::Assistant, "assistant")
        } else {
            (Role::User, "user")
        };
        let content = match raw {
            Some(s) => Value::String(s.into()),
            None => Value::Array(parts.iter().map(|b| b.value.clone()).collect()),
        };
        let hash = message_hash(&json!({"role":label,"content":content}));
        self.candidates
            .entry(hash.clone())
            .or_default()
            .push(Arc::new(Message {
                role,
                hash,
                blocks: parts.to_vec(),
                message_id: id.map(str::to_owned),
            }));
    }
    fn assistant(&mut self, id: &str, parts: &[Block]) {
        self.candidate(parts, Some(id), None);
        for b in parts {
            if b.value["type"] == "tool_use"
                && let Some(call) = b.value["id"].as_str()
            {
                self.calls.insert(call.into(), id.into());
            }
        }
        // A response with no text would match every blob with no text.
        let text = joined(parts);
        if !text.is_empty() {
            self.texts.entry(text).or_insert_with(|| id.into());
        }
    }
    fn blob(&mut self, v: &Value, at: &LineRef) -> Option<()> {
        let hash = v["hash"].as_str()?.to_owned();
        let m = &v["message"];
        let role = match m["role"].as_str()? {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            "system" => Role::System,
            _ => return None,
        };
        let blocks = blocks(&m["content"], at)?;
        let message_id = if role == Role::Assistant {
            blocks
                .iter()
                .filter(|b| b.value["type"] == "tool_use")
                .find_map(|b| self.calls.get(b.value["id"].as_str()?))
                .or_else(|| self.texts.get(&joined(&blocks)))
                .cloned()
        } else {
            None
        };
        self.blobs.insert(
            hash.clone(),
            Arc::new(Message {
                role,
                hash,
                blocks,
                message_id,
            }),
        );
        Some(())
    }
    fn rebuild(
        &self,
        previous: &Requests,
        id: String,
        v: &Value,
        at: LineRef,
    ) -> Result<Request, NotRecorded> {
        let bad = |field: &str| NotRecorded::UnknownFormat {
            line: at.clone(),
            reason: format!("missing or invalid {field}"),
        };
        let mut messages = Vec::new();
        if let Some(base) = v.get("base") {
            let base = base.as_str().ok_or_else(|| bad("base"))?;
            let keep = v["keep"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| bad("keep"))?;
            let prior = previous
                .by_id
                .get(base)
                .ok_or(NotRecorded::NoRequest)?
                .as_ref()
                .map_err(Clone::clone)?;
            messages.extend_from_slice(prior.messages.get(..keep).ok_or_else(|| bad("keep"))?);
        }
        let shape_hash = v["shapeHash"].as_str().ok_or_else(|| bad("shapeHash"))?;
        let shape = self
            .shapes
            .get(shape_hash)
            .ok_or(NotRecorded::NoShape)?
            .clone();
        for hash in v["tail"].as_array().ok_or_else(|| bad("tail"))? {
            let hash = hash.as_str().ok_or_else(|| bad("tail hash"))?;
            let m = self
                .blobs
                .get(hash)
                .or_else(|| {
                    self.candidates
                        .get(hash)?
                        .iter()
                        .rev()
                        .find(|m| m.blocks.last().is_none_or(|b| b.at.line < at.line))
                })
                .ok_or_else(|| NotRecorded::NoMessage { hash: hash.into() })?;
            messages.push(m.clone());
        }
        let mut marker = None;
        if let Some(controls) = v.get("cacheControl") {
            for control in controls.as_array().ok_or_else(|| bad("cacheControl"))? {
                let p = control["path"]
                    .as_array()
                    .ok_or_else(|| bad("cacheControl path"))?;
                if p.first().and_then(Value::as_str) != Some("messages") {
                    continue;
                }
                let index = |i: usize| {
                    p.get(i)
                        .and_then(Value::as_u64)
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| bad("cacheControl index"))
                };
                let message = index(1)?;
                let block = if p.len() == 2 {
                    0
                } else if p.get(2).and_then(Value::as_str) == Some("content") {
                    index(3)?
                } else {
                    return Err(bad("cacheControl path"));
                };
                if messages
                    .get(message)
                    .and_then(|m| m.blocks.get(block))
                    .is_none()
                {
                    return Err(bad("cacheControl position"));
                }
                if marker
                    .as_ref()
                    .is_none_or(|m: &Marker| (message, block) > (m.message, m.block))
                {
                    marker = Some(Marker { message, block });
                }
            }
        }
        Ok(Request {
            id,
            at,
            messages,
            shape,
            marker,
        })
    }
}

impl Requests {
    pub fn read(file: Arc<str>, lines: &[String]) -> Requests {
        let mut out = Self::default();
        let mut catalog = Catalog::default();
        let mut assistant: Option<(String, Vec<Block>)> = None;
        let mut users = Vec::new();
        let mut blobs = Vec::new();
        let mut pending = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let at = LineRef {
                file: file.clone(),
                line: i as u32 + 1,
            };
            let m = &v["message"];
            match v["type"].as_str() {
                Some("assistant") => {
                    let Some(id) = m["id"].as_str() else { continue };
                    if let Some(r) = v["requestRef"].as_str() {
                        out.refs.insert(id.into(), r.into());
                    }
                    // Results may arrive between blocks of the same response.
                    if assistant.as_ref().is_none_or(|(prev, _)| prev != id) {
                        if let Some((id, parts)) = assistant.take() {
                            catalog.assistant(&id, &parts);
                        }
                        users.clear();
                        assistant = Some((id.into(), Vec::new()));
                    }
                    if let Some(parts) = blocks(&m["content"], &at) {
                        let texts = parts.iter().filter(|b| b.value["type"] == "text");
                        out.texts
                            .entry(id.into())
                            .or_default()
                            .extend(texts.cloned());
                        assistant.as_mut().unwrap().1.extend(parts);
                    }
                }
                Some("user") => {
                    let Some(parts) = blocks(&m["content"], &at) else {
                        continue;
                    };
                    if let Some(raw) = m["content"].as_str() {
                        catalog.candidate(&parts, None, Some(raw));
                    }
                    if !users.is_empty() {
                        catalog.candidate(&parts, None, None);
                    }
                    users.extend(parts);
                    catalog.candidate(&users, None, None);
                }
                Some("api-request-shape") => {
                    let s = &v["shape"];
                    if let (Some(hash), Some(system), Some(tools)) = (
                        v["shapeHash"].as_str(),
                        s["system"].as_array(),
                        s["tools"].as_array(),
                    ) {
                        catalog.shapes.insert(
                            hash.into(),
                            Arc::new(Shape {
                                hash: hash.into(),
                                system: system.clone(),
                                tools: tools.clone(),
                                at,
                            }),
                        );
                    }
                }
                Some("api-request-blob") => blobs.push((v, at)),
                Some("api-request") => {
                    if let Some(id) = v["id"].as_str() {
                        pending.push((id.to_owned(), v, at));
                    }
                }
                _ => {}
            }
        }
        if let Some((id, parts)) = assistant {
            catalog.assistant(&id, &parts);
        }
        for (v, at) in blobs {
            catalog.blob(&v, &at);
        }
        for (id, v, at) in pending {
            let request = catalog.rebuild(&out, id.clone(), &v, at);
            out.by_id.insert(id, request);
        }
        out
    }
    /// A response's text blocks with their lines, in file order.
    pub(crate) fn text_of(&self, message_id: &str) -> &[Block] {
        self.texts.get(message_id).map_or(&[], Vec::as_slice)
    }

    pub fn for_response(&self, message_id: &str) -> Result<&Request, NotRecorded> {
        let id = self.refs.get(message_id).ok_or(NotRecorded::NoReference)?;
        self.by_id
            .get(id)
            .ok_or(NotRecorded::NoRequest)?
            .as_ref()
            .map_err(Clone::clone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hashes_match_values_computed_outside_rust() {
        let h = |s: &str| message_hash(&serde_json::from_str(s).unwrap());
        assert_eq!(
            h(r#"{"role":"user","content":"hi"}"#),
            "9017285104d1b249960a30732b8e92f6e2fb3acf8d8e4b2a16c116ad0c1ed211"
        );
        assert_eq!(
            h(r#"{"role":"user","content":[{"type":"text","text":"hi"}]}"#),
            "da3ac0b4d79dbe28c3c6684e1e4d037992df0e519e410c56436a23ecadf5c3c1"
        );
        assert_eq!(
            h(
                r#"{"role":"assistant","content":[{"type":"tool_use","name":"Read","id":"t1","input":{"z":1,"a":{"y":"🙂\n","b":[2,{"d":null,"c":true}]}}}]}"#
            ),
            "3722e2339746730eb241fac6ecdd015d158d3884756b7fbd434e1d4decf948cc"
        );
    }
    fn fixture(name: &str) -> Vec<String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude");
        let dir = if name == "s-solo" {
            "projects/-work-alpha"
        } else {
            "lifetime/projects/-work-beta"
        };
        crate::source::read_lines(&root.join(dir).join(format!("{name}.jsonl"))).unwrap()
    }
    fn requests(name: &str) -> Requests {
        Requests::read("x".into(), &fixture(name))
    }
    #[test]
    fn rebuilds_every_recorded_step() {
        for (name, p, count) in [
            ("l-short", "a", 3),
            ("l-cache", "c", 5),
            ("l-leave", "d", 6),
            ("l-parent", "p", 1),
            ("l-parent/subagents/agent-ab71261d6201a23c7", "r", 2),
        ] {
            let r = requests(name);
            for n in 1..=count {
                r.for_response(&format!("msg_{p}{n}")).unwrap();
            }
        }
    }
    #[test]
    fn merges_results_and_interleaved_lines() {
        let r = requests("l-short");
        let m = &r.for_response("msg_a2").unwrap().messages;
        assert_eq!(
            m.iter().map(|m| m.role).collect::<Vec<_>>(),
            [Role::User, Role::Assistant, Role::User]
        );
        assert_eq!(m[1].message_id.as_deref(), Some("msg_a1"));
        assert_eq!(m[1].blocks.len(), 2);
        assert!(m[1].blocks.iter().all(|b| b.value["type"] == "tool_use"));
        let b = &m[2].blocks;
        assert!(b[..2].iter().all(|b| b.value["type"] == "tool_result"));
        assert_ne!(b[0].at, b[1].at);
    }
    #[test]
    fn blocks_keep_their_lines() {
        let lines = fixture("l-short");
        let r = requests("l-short");
        for b in &r.for_response("msg_a2").unwrap().messages[2].blocks[..2] {
            let v: Value = serde_json::from_str(&lines[b.at.line as usize - 1]).unwrap();
            assert_eq!(
                v["message"]["content"][0]["tool_use_id"],
                b.value["tool_use_id"]
            );
        }
    }
    #[test]
    fn gaps_say_why() {
        let r = requests("l-gaps");
        assert_eq!(r.for_response("msg_g2"), Err(NotRecorded::NoReference));
        assert_eq!(r.for_response("msg_g3"), Err(NotRecorded::NoRequest));
        assert!(matches!(
            r.for_response("msg_g4"),
            Err(NotRecorded::NoMessage { .. })
        ));
        r.for_response("msg_g5").unwrap();
    }
    #[test]
    fn missing_keep_is_unknown_format() {
        let r = Requests::read(
            "x".into(),
            &[
                r#"{"type":"api-request","base":"b","id":"q","tail":[],"shapeHash":"s"}"#.into(),
                r#"{"type":"assistant","message":{"id":"m"},"requestRef":"q"}"#.into(),
            ],
        );
        assert!(
            matches!(r.for_response("m"),Err(NotRecorded::UnknownFormat{line:LineRef{line:1,..},reason}) if reason.contains("keep"))
        );
    }
    #[test]
    fn older_files_have_no_requests() {
        let r = requests("s-solo");
        for l in fixture("s-solo") {
            let v: Value = serde_json::from_str(&l).unwrap();
            if v["type"] == "assistant" {
                assert_eq!(
                    r.for_response(v["message"]["id"].as_str().unwrap()),
                    Err(NotRecorded::NoReference)
                );
            }
        }
    }
    #[test]
    fn blob_without_text_or_known_call_has_no_response() {
        let blob = json!({"role":"assistant","content":[{"type":"tool_use","id":"t9","name":"Read","input":{}}]});
        let lines = [
            json!({"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Read","input":{}}]}}),
            json!({"type":"api-request-shape","shapeHash":"s","shape":{"system":[],"tools":[]}}),
            json!({"type":"api-request-blob","hash":"b","message":blob}),
            json!({"type":"api-request","id":"q","shapeHash":"s","tail":["b"]}),
            json!({"type":"assistant","requestRef":"q","message":{"id":"m2","content":[]}}),
        ]
        .map(|v| v.to_string());
        let r = Requests::read("x".into(), &lines);
        assert_eq!(r.for_response("m2").unwrap().messages[0].message_id, None);
    }
    #[test]
    fn line_that_is_not_json_is_skipped() {
        let mut lines = fixture("l-short");
        lines.push("{".into());
        assert_eq!(requests("l-short"), Requests::read("x".into(), &lines));
    }
}
