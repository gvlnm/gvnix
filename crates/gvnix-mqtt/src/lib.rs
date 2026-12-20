//! gvnix MQTT publisher for mqtt out-ports (02 §7.1.2, release 0.1 preview).
//!
//! MQTT 3.1.1, publish only: CONNECT (clean session, an optional last will and keepalive),
//! PUBLISH at QoS 0 or 1, PUBACK, PINGREQ, DISCONNECT. A batch is sent whole and then its acknowledgements are awaited; a
//! connection found dropped is opened again once and the unacknowledged messages are sent
//! again with DUP (at-least-once). Every connection is made by the caller's connector
//! (`gvnix_s3::Connector`), so gvnix's `net.connect` policy and audit see each one; TLS as
//! gvnix-s3's (rustls, Linux only in 0.1, a per-broker CA).

#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod packet;
mod publisher;

pub use publisher::{Config, Message, Publisher, Qos, Will, valid_topic};

#[cfg(test)]
mod tests;
