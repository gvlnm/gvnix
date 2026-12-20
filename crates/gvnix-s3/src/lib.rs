//! gvnix S3 client for s3 ports (02 §7.1, release 0.1 preview).
//!
//! Synchronous: GetObject streamed and resumed with a range after a dropped connection
//! (the ETag pinned, so a changed object is an error), PutObject, and the multipart upload,
//! committed by `ObjectWriter::finish` and aborted on error or when dropped unfinished.
//! Every connection is made by the caller's [`http::Connector`], so gvnix's `net.connect`
//! policy and audit see each one. TLS by rustls (ring) with the system's roots.

pub mod client;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub use gvnix_http as http;
pub mod sign;

pub use client::{Client, Config, Credentials, ObjectReader, ObjectWriter, cred_fields};
pub use http::{Connector, Endpoint};

#[cfg(test)]
mod tests;
