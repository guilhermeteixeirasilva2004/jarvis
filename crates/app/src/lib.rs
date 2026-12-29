//! Composição dos módulos do Nexus.

mod bridges;
pub mod chat;
pub mod config;
mod conversation;
pub mod database;
pub mod desktop;
pub mod environment;
mod episodes;
pub mod gpu;
mod interrupts;
mod lesson;
pub mod memory;
pub mod model_file;
pub mod model_server;
pub mod notes;
pub mod paths;
pub mod project;
mod remember;
mod screen;
pub mod startup;
mod system_clock;
pub mod undo;
mod view;

pub use bridges::{GuardedTools, PolicyBridge};
pub use conversation::Conversation;
pub use episodes::past_tasks;
pub use interrupts::Interrupts;
pub use remember::Remember;
pub use screen::Screen;
pub use system_clock::SystemClock;
pub use view::View;
