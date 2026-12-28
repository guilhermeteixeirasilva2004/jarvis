//! Tipos compartilhados mínimos entre os módulos. Sem E/S.

mod clock;
mod id;
mod timestamp;
mod tool_name;

pub use clock::{Clock, ManualClock};
pub use id::{ActionId, IdError, SessionId, StepId, TaskId};
pub use timestamp::{Date, Timestamp};
pub use tool_name::{ToolName, ToolNameError};
