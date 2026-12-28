//! Caminho único de toda ação com efeito: política, permissão, execução e
//! auditoria, nesta ordem (`docs/CONTRATOS.md`, seção 8).

mod permission;
mod service;
mod tool;

pub use permission::Authorized;
pub use service::{
    ActionRequest, AuditUnavailable, Authorization, Decision, Flow, PolicyGuard, ToolReport,
    ToolService,
};
pub use tool::{RunLimits, Tool, ToolCall, ToolDefinition, ToolFailure, ToolOutput};
