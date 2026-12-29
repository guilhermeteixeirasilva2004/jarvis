//! `jarvisd servir`: a conversa pelo soquete local, para a interface.
//! Formato das mensagens: `docs/CONTRATOS.md`, seção 8.

mod link;
mod protocol;
mod serve;

pub use link::Link;
pub use serve::{Service, socket_path};
