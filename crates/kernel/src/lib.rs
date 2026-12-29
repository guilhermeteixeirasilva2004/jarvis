//! Tipos compartilhados mínimos entre os módulos. Sem E/S.

mod clock;
mod effect;
mod id;
mod risk;
mod timestamp;
mod tool_error;
mod tool_name;

pub use clock::{Clock, ManualClock};
pub use effect::{CommitPlan, Effect, FileChange, PushPlan, is_main_branch};
pub use id::{ActionId, IdError, SessionId, StepId, TaskId};
pub use risk::Risk;
pub use timestamp::{Date, Timestamp};
pub use tool_error::{ErrorCode, ToolError};
pub use tool_name::{ToolName, ToolNameError};
