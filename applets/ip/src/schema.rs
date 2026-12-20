use crate::args::Obj;
use gvnix_applet_api::net::{ADDR, LINK, NEIGH, ROUTE};
use gvnix_applet_api::prelude::*;

/// The object's schema (spec card §4), every field present (§4.1).
pub fn schema(obj: Obj) -> Arc<Schema> {
    match obj {
        Obj::Link => LINK::schema(),
        Obj::Addr => ADDR::schema(),
        Obj::Route => ROUTE::schema(),
        Obj::Neigh => NEIGH::schema(),
    }
}
