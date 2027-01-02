//! The linkage contract between the gvnix core and applets.
//!
//! The document of record is `docs/04-linkage-contract.md`; this crate and that document are
//! kept in sync, and [`API_VERSION`] is bumped on every contract change.
//!
//! Applets import everything through `use gvnix_applet_api::prelude::*;`. The items marked
//! `#[doc(hidden)]` are for the runner and the test harness only.

extern crate self as gvnix_applet_api;

mod applet;
mod auth;
pub mod checksum;
pub mod collate;
pub mod cred;
mod ctx;
pub mod dirfd;
mod errors;
pub mod examples;
pub mod formats;
pub mod fs;
pub mod getopt;
pub mod gnu;
mod input;
pub mod locale;
pub mod net;
mod output;
mod plan;
pub mod procs;
mod quote;
mod registry;
/// Snapshot files (01 M5.7): the sqlite rows `--snapshot` writes, `updatedb` builds and
/// `--diff`/`locate` read; keys, the differ, the two places. Linux only for now.
pub mod snapshot;
mod stage;
pub mod term;
pub mod testing;
pub mod usage_examples;
pub mod version;
pub mod walk;
/// Store backends (F16, api-0.77): `RunCtx::store_cfg` says which backend the stage was
/// asked for (`--store`, `GVNIX_STORE`); [`store::ByteStore`] is the sqlite backend for an
/// applet that can turn its sort key into order-preserving bytes (`sort`).
pub mod store {
    pub use gvnix_store::{Backend, ByteReader, ByteStore, StoreCfg};
}
mod text;

pub use applet::{AppletImpl, AppletKind, AppletMeta, InputKind, PortDef};
pub use auth::{Authz, Constraints, Principal};
pub use collate::{Collation, Prepared};
pub use ctx::{
    Captured, ChildExit, ClockScope, EnvDelta, ExternalChild, FileWatcher, ParseCtx, PlanCtx,
    RunCtx, SecretOpts, Tail, Timestamp, Waited,
};
pub use errors::{PlanError, RunError, UsageError};
pub use fs::{
    AuthFs, CanonLinks, CanonMode, DirEntry, DirHandle, DirIter, Mode, ReadHandle, WriteHandle,
    WriteOpts,
};
pub use gvnix_macros::define_schema;
pub use gvnix_sys::{
    GroupEntry, MountEntry, Passwd, ProcHandle, ProcInfo, ProcRef, ProcessIds, SetTime, Signalled,
    Snapshot, UtsName, Want, dev_major, dev_minor, errno_name, etc_file, fs_type_name, grouplist,
    joint, mount_for_path, parse_group, parse_mountinfo, parse_passwd, signal_name, signal_number,
    signals, slashes,
};
pub use input::{ChunkIter, Input, LineIter, RowIter};
pub use output::{Committing, Output, PositionProbe, RowBuilder};
pub use plan::{
    AggExpr, Cmp, Described, DescribedBuilder, EarlyFilter, EarlyRow, FilterSupport, OutputKind,
    PlanFragment, Requirements, SortKey, Supports,
};
pub use quote::{QuoteStyle, error_text, gnu_error, quote_arg, quote_name, quote_path};
pub use registry::{
    DynApplet, Packaged, ParseFailure, ParsedArgs, Registration, StaticTables, adapt, built_in,
    find, finish_run, install_option_tables, install_packaged, option_table_from_clap, parse_plain,
    registered,
};
pub use stage::{
    ErrRecordExt, ErrRouter, InputSource, Lockstep, Operand, OperandError, Operands, OutputTarget,
    Select, StageIo,
};
pub use text::{RowRef, TextFormatter, TextWriter, render_value};
pub use version::{gvnix_version_line, version_text, version_text_with};

/// Version of the contract. Bumped on every change; tagged `api-X.Y` in git.
pub const API_VERSION: &str = "0.175";

/// Flow control after an emit (04 §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// Downstream closed: stop all work and return `Ok(Status::OK)` promptly.
    Stop,
}

#[doc(hidden)]
pub mod __private {
    pub use gvnix_core::{
        FieldCost, FieldDef, FieldId, LogicalType, PlatformSet, Schema, SchemaId,
    };
    pub use inventory;
    pub use std::sync::Arc;
}

/// Registers an applet with the multicall dispatcher. Use exactly once, in `lib.rs`.
#[macro_export]
macro_rules! register_applet {
    ($ty:ty) => {
        $crate::__private::inventory::submit! {
            $crate::Registration::new::<$ty>()
        }
    };
}

/// Everything an applet imports: `use gvnix_applet_api::prelude::*;`
pub mod prelude {
    pub use crate::ctx::FileWatcher;
    pub use crate::fs::{
        Access, CanonLinks, CanonMode, DirEntry, DirHandle, FileKind, FileMeta, FsStats, LinkKind,
        Mode, WriteOpts,
    };
    pub use crate::gnu::{
        self, EscapeDecoder, Files0From, GnuCount, GnuMode, GnuParseError, Sign, SuffixGen, Tz,
        format_gnu_time, human_size, parse_gnu_count, parse_gnu_date, parse_gnu_mode,
        parse_gnu_mode_bits, parse_gnu_size,
    };
    pub use crate::{
        AggExpr, AppletImpl, AppletKind, AppletMeta, ChildExit, Collation, Described, EarlyFilter,
        EarlyRow, EnvDelta, ErrRecordExt, FilterSupport, Flow, GroupEntry, Input, InputKind,
        MountEntry, Operand, OperandError, OutputKind, ParseCtx, Passwd, PlanCtx, PlanError,
        PlanFragment, PortDef, ProcessIds, QuoteStyle, Requirements, RowRef, RunCtx, RunError,
        SortKey, StageIo, Supports, TextFormatter, TextWriter, Timestamp, UsageError, UtsName,
        define_schema, error_text, gnu_error, mount_for_path, quote_arg, quote_name, quote_path,
        register_applet,
    };
    pub use clap::{self, Arg, ArgAction, ArgMatches, Command, value_parser};
    pub use gvnix_core::{
        Action, ActionClass, ActionDef, ErrRecord, FieldCost, FieldId, LogicalType, PlatformSet,
        Resource, Rng, Schema, Status, Value,
    };
    pub use gvnix_sys::{ErrnoExt, WatchEvent, WatchId, WatchOn};
    pub use std::ffi::{OsStr, OsString};
    pub use std::io::Write as _;
    pub use std::path::{Path, PathBuf};
    pub use std::sync::Arc;
    pub use {bstr, memchr, regex, time};
}
