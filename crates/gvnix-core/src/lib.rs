//! The gvnix data model (02 §2) and action types (02 §9.2): values, schemas, messages
//! (envelope + frame), batches, error records, status, actions.

mod action;
pub mod codec;
mod human;
mod message;
mod netclass;
mod rng;
mod schema;
mod status;
mod value;

pub use action::{Action, ActionClass, ActionDef, Resource};
pub use human::human_size;
pub use message::{Batch, Envelope, ErrRecord, Frame, Message, PortRef, SchemaRef, Sequencer};
pub use netclass::{AddrClass, NetTarget};
pub use rng::Rng;
pub use schema::{
    EvolutionError, FieldCost, FieldDef, FieldId, LogicalType, PlatformSet, Schema, SchemaId,
    build_id,
};
pub use status::Status;
pub use value::{Value, float_text};
