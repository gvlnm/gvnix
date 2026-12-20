//! Messages between stages: an [`Envelope`] (header) plus a [`Frame`] (body) (02 §2.3).
//!
//! Applets never see envelopes: `gvnix-applet-api`'s `StageIo` adds and strips them.

use crate::{Schema, SchemaId, Status, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;

/// Compact key of an announced schema (never the full schema).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SchemaRef {
    pub id: SchemaId,
    /// Hash of the field list *and* the presence mask.
    pub hash: [u8; 16],
}

impl SchemaRef {
    pub fn of(s: &Schema) -> SchemaRef {
        let mut h = Sha256::new();
        h.update(s.id.applet.as_bytes());
        h.update([0]);
        h.update(s.id.version.as_bytes());
        h.update([0]);
        h.update(s.id.build_id);
        for (f, p) in s.fields.iter().zip(&s.present) {
            h.update(f.path.as_bytes());
            h.update([0, f.ty as u8, f.cost as u8, f.platforms.0, u8::from(*p)]);
        }
        let mut hash = [0u8; 16];
        hash.copy_from_slice(&h.finalize()[..16]);
        SchemaRef {
            id: s.id.clone(),
            hash,
        }
    }
}

/// The logical stream a message belongs to: a named, indexed port of the sending stage.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PortRef {
    pub name: Arc<str>,
    /// Index of the port among the stage's ports of that direction (`in0`, `in1`, …).
    pub index: u32,
}

impl PortRef {
    pub fn new(name: &str, index: u32) -> PortRef {
        PortRef {
            name: name.into(),
            index,
        }
    }
}

/// Message header.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Envelope {
    pub port: PortRef,
    /// The announced schema the body uses (`None` for `Bytes`, `Err`, and `Eos`).
    pub schema: Option<SchemaRef>,
    /// Per-port sequence number, starting at 0.
    pub seq: u64,
    pub flags: u16,
}

impl Envelope {
    /// The first message on this port.
    pub const FIRST: u16 = 1;
    /// The last message on this port (set on `Eos`).
    pub const LAST: u16 = 2;
    /// A `SchemaAnnounce` that replaces an earlier schema mid-stream.
    pub const SCHEMA_CHANGE: u16 = 4;
}

/// Structured rows (target ~1024 rows or ~64 KiB per batch).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Batch {
    pub schema: Arc<Schema>,
    /// Rows in schema order; fields not in `present` hold `Value::Absent`.
    pub rows: Vec<Vec<Value>>,
    /// Selection vector: when set, only these row indexes belong to this batch.
    pub sel: Option<Arc<[u32]>>,
}

impl Batch {
    pub fn new(schema: Arc<Schema>, rows: Vec<Vec<Value>>) -> Batch {
        Batch {
            schema,
            rows,
            sel: None,
        }
    }

    /// Number of selected rows.
    pub fn len(&self) -> usize {
        self.sel.as_ref().map_or(self.rows.len(), |s| s.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The selected rows, in order.
    pub fn iter(&self) -> impl Iterator<Item = &[Value]> + '_ {
        let all = self.sel.is_none();
        let n = if all { self.rows.len() } else { 0 };
        let sel = self.sel.as_deref().unwrap_or(&[]);
        (0..n).map(move |i| self.rows[i].as_slice()).chain(
            sel.iter()
                .filter_map(move |&i| self.rows.get(i as usize).map(Vec::as_slice)),
        )
    }
}

/// A structured error record, sent on the `err` port (`gvnix.err@1` schema).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ErrRecord {
    pub applet: String,
    /// `Str` or `Bytes` (file names are never lossy-converted).
    pub path: Option<Value>,
    /// Symbolic errno (`ENOENT`, `EACCES`, …).
    pub errno: Option<String>,
    pub code: Option<i64>,
    /// The GNU-style message without the `<applet>: ` prefix.
    pub message: String,
    pub lineno: Option<u64>,
}

impl ErrRecord {
    pub fn new(applet: &str, message: impl Into<String>) -> ErrRecord {
        ErrRecord {
            applet: applet.into(),
            path: None,
            errno: None,
            code: None,
            message: message.into(),
            lineno: None,
        }
    }

    pub fn path(mut self, p: &Path) -> ErrRecord {
        self.path = Some(Value::from(p.as_os_str()));
        self
    }

    /// The text rendering: `<applet>: <message>`.
    pub fn render(&self) -> String {
        format!("{}: {}", self.applet, self.message)
    }

    /// The record as a row of [`Schema::err`].
    pub fn to_row(&self) -> Vec<Value> {
        vec![
            Value::from(self.applet.as_str()),
            self.path.clone().unwrap_or(Value::Null),
            Value::from(self.errno.clone()),
            Value::from(self.code),
            Value::from(self.message.as_str()),
            Value::from(self.lineno),
        ]
    }
}

/// A message body.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Frame {
    /// Sent once per (port, schema) before the first batch that uses it.
    SchemaAnnounce(Arc<Schema>),
    Batch(Batch),
    /// Legacy text/binary chunk (target ~64 KiB).
    Bytes(bytes::Bytes),
    Err(ErrRecord),
    /// End of this port's stream; carries the exit status.
    Eos(Status),
    /// The producer's byte stream restarts here (api-0.38): `tail -F` reopened a rotated
    /// file or found its file truncated. A record split across it is incomplete. Readers
    /// that decode records re-sync here; byte and line readers ignore it.
    Boundary,
}

/// One message: header plus body.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Message {
    pub env: Envelope,
    pub body: Frame,
}

/// Builds envelopes for one output port: sequence numbers, the `FIRST`/`LAST` flags, and
/// a `SchemaAnnounce` exactly once per schema before the first batch that uses it.
#[derive(Debug)]
pub struct Sequencer {
    port: PortRef,
    seq: u64,
    announced: Option<(Arc<Schema>, SchemaRef)>,
}

impl Sequencer {
    pub fn new(port: PortRef) -> Sequencer {
        Sequencer {
            port,
            seq: 0,
            announced: None,
        }
    }

    fn env(&mut self, schema: Option<SchemaRef>, mut flags: u16) -> Envelope {
        if self.seq == 0 {
            flags |= Envelope::FIRST;
        }
        let e = Envelope {
            port: self.port.clone(),
            schema,
            seq: self.seq,
            flags,
        };
        self.seq += 1;
        e
    }

    /// The messages that carry `body`: a `SchemaAnnounce` first when a batch uses a
    /// schema not yet announced on this port.
    pub fn wrap(&mut self, body: Frame) -> Vec<Message> {
        let mut v = Vec::with_capacity(2);
        let schema = match &body {
            Frame::Batch(b) => Some(self.schema_ref(&b.schema, &mut v)),
            _ => None,
        };
        let flags = if matches!(body, Frame::Eos(_)) {
            Envelope::LAST
        } else {
            0
        };
        let env = self.env(schema, flags);
        v.push(Message { env, body });
        v
    }

    fn schema_ref(&mut self, s: &Arc<Schema>, out: &mut Vec<Message>) -> SchemaRef {
        if let Some((a, r)) = &self.announced
            && (Arc::ptr_eq(a, s) || **a == **s)
        {
            return r.clone();
        }
        let r = SchemaRef::of(s);
        let flags = if self.announced.is_some() {
            Envelope::SCHEMA_CHANGE
        } else {
            0
        };
        let env = self.env(Some(r.clone()), flags);
        out.push(Message {
            env,
            body: Frame::SchemaAnnounce(s.clone()),
        });
        self.announced = Some((s.clone(), r.clone()));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FieldCost, FieldDef, LogicalType};

    fn text_batch(lines: &[&str]) -> Batch {
        Batch::new(
            Schema::text(),
            lines
                .iter()
                .enumerate()
                .map(|(i, l)| vec![Value::from(*l), Value::U64(i as u64 + 1)])
                .collect(),
        )
    }

    #[test]
    fn schema_announced_once_per_port_and_schema() {
        let mut s = Sequencer::new(PortRef::new("out", 0));
        let m1 = s.wrap(Frame::Batch(text_batch(&["a"])));
        assert_eq!(m1.len(), 2);
        assert!(matches!(m1[0].body, Frame::SchemaAnnounce(_)));
        assert_eq!(m1[0].env.flags & Envelope::FIRST, Envelope::FIRST);
        assert_eq!(m1[1].env.schema, m1[0].env.schema);
        let m2 = s.wrap(Frame::Batch(text_batch(&["b"])));
        assert_eq!(m2.len(), 1, "same schema: no second announce");
        assert_eq!(m2[0].env.seq, 2);
        assert_eq!(m2[0].env.flags & Envelope::FIRST, 0);
    }

    #[test]
    fn schema_change_mid_stream() {
        let mut s = Sequencer::new(PortRef::new("out", 0));
        s.wrap(Frame::Batch(text_batch(&["a"])));
        let other = Arc::new(Schema::new(
            SchemaId::new("x", "1"),
            vec![FieldDef::new("n", LogicalType::U64, FieldCost::Free, "n")],
        ));
        let m = s.wrap(Frame::Batch(Batch::new(other, vec![vec![Value::U64(1)]])));
        assert_eq!(m.len(), 2);
        assert_eq!(
            m[0].env.flags & Envelope::SCHEMA_CHANGE,
            Envelope::SCHEMA_CHANGE
        );
        assert_ne!(m[0].env.schema, Some(SchemaRef::of(&Schema::text())));
    }

    #[test]
    fn eos_is_last_and_seq_is_monotonic() {
        let mut s = Sequencer::new(PortRef::new("out", 0));
        let a = s.wrap(Frame::Bytes(bytes::Bytes::from_static(b"x")));
        let b = s.wrap(Frame::Eos(Status::OK));
        assert_eq!((a[0].env.seq, b[0].env.seq), (0, 1));
        assert_eq!(b[0].env.flags, Envelope::LAST);
        assert_eq!(a[0].env.schema, None);
    }

    #[test]
    fn schema_ref_depends_on_presence() {
        let full = Schema::text();
        let part = full.with_present(&["line"]).unwrap();
        assert_ne!(SchemaRef::of(&full), SchemaRef::of(&part));
        assert_eq!(SchemaRef::of(&full), SchemaRef::of(&Schema::text()));
    }

    #[test]
    fn selection_vector() {
        let mut b = text_batch(&["a", "b", "c"]);
        assert_eq!(b.len(), 3);
        b.sel = Some(Arc::from(&[2u32, 0][..]));
        let got: Vec<_> = b.iter().map(|r| r[0].clone()).collect();
        assert_eq!(got, vec![Value::from("c"), Value::from("a")]);
        assert_eq!(b.len(), 2);
    }

    #[test]
    fn err_record_row_and_render() {
        let mut e =
            ErrRecord::new("cat", "nope: No such file or directory").path(Path::new("nope"));
        e.errno = Some("ENOENT".into());
        assert_eq!(e.render(), "cat: nope: No such file or directory");
        let row = e.to_row();
        assert_eq!(row.len(), Schema::err().fields.len());
        assert_eq!(row[2], Value::from("ENOENT"));
        assert_eq!(row[3], Value::Null);
    }

    #[test]
    fn serde_round_trip_every_frame() {
        let mut s = Sequencer::new(PortRef::new("out", 0));
        let mut msgs = s.wrap(Frame::Batch(text_batch(&["a", "b"])));
        msgs.extend(s.wrap(Frame::Bytes(bytes::Bytes::from_static(b"\x00\xff"))));
        msgs.extend(s.wrap(Frame::Err(ErrRecord::new("cat", "boom"))));
        msgs.extend(s.wrap(Frame::Eos(Status::code(3))));
        for m in msgs {
            let j = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<Message>(&j).unwrap(), m);
        }
    }
}
