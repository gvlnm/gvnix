//! MQTT 3.1.1 packets a publisher sends and reads (OASIS mqtt-v3.1.1, §2-3).

use std::io::{self, Read};

pub const CONNECT: u8 = 1;
pub const CONNACK: u8 = 2;
pub const PUBLISH: u8 = 3;
pub const PUBACK: u8 = 4;
pub const PINGREQ: u8 = 12;
pub const PINGRESP: u8 = 13;
pub const DISCONNECT: u8 = 14;

/// The largest remaining length the protocol can express (§2.2.3).
pub const MAX_REMAINING: usize = 268_435_455;

fn put_len(out: &mut Vec<u8>, mut n: usize) {
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
}

fn put_str(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s);
}

fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 5);
    out.push(first);
    put_len(&mut out, body.len());
    out.extend_from_slice(body);
    out
}

/// A last will (§3.1.2.5): what the broker publishes for the client when the connection is
/// lost without a DISCONNECT (a crash, a dead node, a keepalive that ran out).
#[derive(Clone, Copy, Debug)]
pub struct WillPacket<'a> {
    pub topic: &'a str,
    pub payload: &'a [u8],
    pub qos: u8,
    pub retain: bool,
}

/// CONNECT with a clean session, keepalive `keepalive` seconds (0: off) and an optional
/// last will.
pub fn connect(
    client_id: &str,
    will: Option<WillPacket<'_>>,
    username: Option<&str>,
    password: Option<&[u8]>,
    keepalive: u16,
) -> Vec<u8> {
    let mut b = Vec::new();
    put_str(&mut b, b"MQTT");
    b.push(4); // protocol level 3.1.1
    let mut flags = 0x02; // clean session
    if let Some(w) = &will {
        flags |= 0x04 | ((w.qos & 3) << 3);
        if w.retain {
            flags |= 0x20;
        }
    }
    if username.is_some() {
        flags |= 0x80;
    }
    if password.is_some() {
        flags |= 0x40;
    }
    b.push(flags);
    b.extend_from_slice(&keepalive.to_be_bytes());
    put_str(&mut b, client_id.as_bytes());
    if let Some(w) = &will {
        put_str(&mut b, w.topic.as_bytes());
        put_str(&mut b, w.payload);
    }
    if let Some(u) = username {
        put_str(&mut b, u.as_bytes());
    }
    if let Some(p) = password {
        put_str(&mut b, p);
    }
    packet(CONNECT << 4, &b)
}

/// PUBLISH. `id` is required for QoS 1, absent for QoS 0.
pub fn publish(topic: &str, payload: &[u8], qos: u8, retain: bool, dup: bool, id: u16) -> Vec<u8> {
    let mut b = Vec::with_capacity(topic.len() + payload.len() + 4);
    put_str(&mut b, topic.as_bytes());
    if qos > 0 {
        b.extend_from_slice(&id.to_be_bytes());
    }
    b.extend_from_slice(payload);
    let first = (PUBLISH << 4) | (u8::from(dup) << 3) | (qos << 1) | u8::from(retain);
    packet(first, &b)
}

pub fn puback(id: u16) -> Vec<u8> {
    packet(PUBACK << 4, &id.to_be_bytes())
}

pub fn connack(code: u8) -> Vec<u8> {
    packet(CONNACK << 4, &[0, code])
}

pub fn disconnect() -> Vec<u8> {
    vec![DISCONNECT << 4, 0]
}

/// One packet read whole: (first byte, body). An end of stream before its first byte is
/// `UnexpectedEof`, as a cut inside one is.
pub fn read(r: &mut dyn Read, max: usize) -> io::Result<(u8, Vec<u8>)> {
    let mut first = [0u8];
    r.read_exact(&mut first)?;
    let mut len = 0usize;
    let mut mul = 1usize;
    for i in 0..4 {
        let mut b = [0u8];
        r.read_exact(&mut b)?;
        len += usize::from(b[0] & 0x7f) * mul;
        if b[0] & 0x80 == 0 {
            break;
        }
        if i == 3 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "mqtt: bad packet length",
            ));
        }
        mul *= 128;
    }
    if len > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("mqtt: a {len}-byte packet (limit {max})"),
        ));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok((first[0], body))
}

/// The text of a CONNACK return code (§3.2.2.3).
pub fn connack_text(code: u8) -> &'static str {
    match code {
        1 => "the broker does not speak MQTT 3.1.1",
        2 => "the client id was refused",
        3 => "the broker is unavailable",
        4 => "bad user name or password",
        5 => "not authorized",
        _ => "refused",
    }
}

/// PINGREQ (§3.12).
pub fn pingreq() -> Vec<u8> {
    vec![PINGREQ << 4, 0]
}
