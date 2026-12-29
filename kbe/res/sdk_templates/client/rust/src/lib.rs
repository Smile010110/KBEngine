#![forbid(unsafe_code)]
//! Generated KBEngine client. Use a dedicated output directory, regenerated as a unit.
#[macro_use]
mod bindings;
mod errors;
mod messages;
mod session;
mod wire;
mod world;
pub mod schema;
pub use errors::server_error;
pub use messages::{MESSAGES, SCRIPT_VERSION, VERSION};
pub use schema::{Callback, Entity};
pub use session::*;
pub use wire::*;
pub use world::*;

pub const PROTOCOL_MD5: &str = "@{KBE_SERVER_PROTO_MD5}";
pub const ENTITY_MD5: &str = "@{KBE_SERVER_ENTITYDEF_MD5}";
pub const ALIAS_ENTITY_ID: bool = @{KBE_USE_ALIAS_ENTITYID};
pub const LOGIN_PORT: u16 = @{KBE_LOGIN_PORT};
pub const UPDATE_HZ: u32 = @{KBE_UPDATEHZ};

#[derive(Debug)]
pub struct Rpc(Vec<u8>);

impl Rpc {
    fn new(message: &str, body: &[u8]) -> std::io::Result<Self> {
        frame(message, body).map(Self)
    }
    pub fn bytes(&self) -> &[u8] { &self.0 }
}
