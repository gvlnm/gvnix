//! In place of the codec, in a build without the C library.

use super::{Fail, Sizes, Unpack};
use crate::frame::{Source, Target};
use std::io;

/// How to pack.
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    pub level: i32,
    pub workers: u32,
    pub job: u32,
    pub long: Option<u32>,
    pub check: bool,
    pub content_size: bool,
    pub size: Option<u64>,
}

#[derive(Debug)]
pub struct Decoder(());

fn none() -> Fail {
    Fail::Read(io::Error::new(
        io::ErrorKind::Unsupported,
        "this build of gvnix has no zstd library",
    ))
}

pub fn encode(
    _: &mut Source<'_>,
    _: &mut dyn Target,
    _: &Settings,
    _: &dyn Fn() -> bool,
) -> Result<Sizes, Fail> {
    Err(none())
}

pub fn max_level() -> i32 {
    22
}

impl Decoder {
    pub fn start(_: &mut Source<'_>, _: &Unpack) -> Result<Decoder, Fail> {
        Err(none())
    }

    pub fn run(self, _: &mut Source<'_>, _: &mut dyn Target) -> (Sizes, Result<(), Fail>) {
        (Sizes::default(), Err(none()))
    }
}
