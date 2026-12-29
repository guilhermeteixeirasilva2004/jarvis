use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nexus_kernel::{ActionId, Clock, Effect, FileChange, Risk, ToolName};

use crate::approval::shown_change;
use crate::audit::detail;
use crate::{
    Answer, ApprovalPrompt, ApprovalRequest, AuditError, AuditEvent, AuditEventKind, AuditLog,
    DecidedBy, Rules, Undo,
};

#[derive(Debug, Clone, Copy)]
pub struct ActionView<'a> {
    pub id: ActionId,
    pub tool: &'a ToolName,
    pub arguments: &'a str,
    pub arguments_hash: &'a str,
    pub effects: &'a [Effect],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Já registrada como autorizada.
    Allowed,
    DeniedByPolicy,
    DeniedByUser,
    Stopped,
    /// Não deu para registrar, então a ação não pode acontecer.
    Unavailable,
}

pub struct Policy<'a> {
    rules: Rules,
    prompt: &'a dyn ApprovalPrompt,
    audit: &'a dyn AuditLog,
    clock: &'a dyn Clock,
    /// Ligado na primeira falha de gravação; só uma nova partida, que confere a
    /// auditoria inteira, desliga.
    locked: AtomicBool,
}

impl<'a> Policy<'a> {
    pub const fn new(
        rules: Rules,
        prompt: &'a dyn ApprovalPrompt,
        audit: &'a dyn AuditLog,
        clock: &'a dyn Clock,
    ) -> Self {
        Self {
            rules,
            prompt,
            audit,
            clock,
            locked: AtomicBool::new(false),
        }
    }

    /// Devolve também quanto tempo ficou esperando pelo usuário.
    pub fn authorize(
        &self,
        action: ActionView<'_>,
        is_cancelled: &dyn Fn() -> bool,
    ) -> (Verdict, Duration) {
        let risk = self.rules.classify(action.effects);
        let (verdict, waited) = if self.locked.load(Ordering::Relaxed) {
            (Verdict::Unavailable, Duration::ZERO)
        } else {
            self.decide(action, risk, is_cancelled)
        };
        let decision = match verdict {
            Verdict::Allowed => "allow",
            Verdict::DeniedByPolicy => "deny",
            Verdict::DeniedByUser => "deny_user",
            Verdict::Stopped => "stop",
            Verdict::Unavailable => "unavailable",
        };
        metrics::counter!(
            "nexus_policy_decisions_total", "level" => risk.as_str(), "decision" => decision
        )
        .increment(1);
        tracing::info!(action_id = %action.id, risk = risk.as_str(), decision, "policy decision");
        (verdict, waited)
    }

    fn decide(
        &self,
        action: ActionView<'_>,
        risk: Risk,
        is_cancelled: &dyn Fn() -> bool,
    ) -> (Verdict, Duration) {
        match risk {
            Risk::R0 | Risk::R1 | Risk::R2 => {
                (self.allow(action, risk, DecidedBy::Policy), Duration::ZERO)
            }
            Risk::R3 | Risk::R4 => {
                let started = self.clock.monotonic();
                let effects: Vec<String> = action
                    .effects
                    .iter()
                    .map(|effect| self.rules.describe(effect))
                    .collect();
                let files: Vec<FileChange> = action
                    .effects
                    .iter()
                    .filter_map(|effect| match effect {
                        Effect::GitCommit(plan) => Some(&plan.files),
                        _ => None,
                    })
                    .flatten()
                    .map(shown_change)
                    .collect();
                let request = ApprovalRequest {
                    tool: action.tool,
                    risk,
                    arguments: action.arguments,
                    effects: &effects,
                    files: &files,
                    undo: Undo::of(action.effects),
                };
                let answer = self.prompt.ask(request, is_cancelled);
                let waited = self.clock.monotonic().saturating_sub(started);
                metrics::histogram!("nexus_approval_wait_seconds", "level" => risk.as_str())
                    .record(waited.as_secs_f64());
                let verdict = match answer {
                    Answer::Yes => self.allow(action, risk, DecidedBy::User),
                    Answer::No => self.deny(action, risk, DecidedBy::User, Verdict::DeniedByUser),
                    Answer::Stop => self.deny(action, risk, DecidedBy::User, Verdict::Stopped),
                };
                (verdict, waited)
            }
            Risk::R5 => (
                self.deny(action, risk, DecidedBy::Policy, Verdict::DeniedByPolicy),
                Duration::ZERO,
            ),
        }
    }

    /// Registra como terminou uma ação que foi autorizada.
    pub fn record_result(&self, action: ActionView<'_>, succeeded: bool) -> Result<(), AuditError> {
        let risk = self.rules.classify(action.effects);
        let decided_by = if risk <= Risk::R2 {
            DecidedBy::Policy
        } else {
            DecidedBy::User
        };
        let kind = if succeeded {
            AuditEventKind::Succeeded
        } else {
            AuditEventKind::Failed
        };
        self.append(action, risk, decided_by, kind)
    }

    fn allow(&self, action: ActionView<'_>, risk: Risk, decided_by: DecidedBy) -> Verdict {
        match self.append(action, risk, decided_by, AuditEventKind::Authorized) {
            Ok(()) => Verdict::Allowed,
            Err(_) => Verdict::Unavailable,
        }
    }

    fn deny(
        &self,
        action: ActionView<'_>,
        risk: Risk,
        decided_by: DecidedBy,
        verdict: Verdict,
    ) -> Verdict {
        // Negar não depende da auditoria; a falha já bloqueou as próximas ações.
        let _ = self.append(action, risk, decided_by, AuditEventKind::Denied);
        verdict
    }

    fn append(
        &self,
        action: ActionView<'_>,
        risk: Risk,
        decided_by: DecidedBy,
        kind: AuditEventKind,
    ) -> Result<(), AuditError> {
        let event = AuditEvent {
            at: self.clock.now(),
            action: action.id,
            kind,
            tool: action.tool.clone(),
            risk,
            decided_by,
            detail: detail(action.arguments_hash, action.effects),
        };
        self.audit.append(&event).inspect_err(|error| {
            self.locked.store(true, Ordering::Relaxed);
            metrics::counter!("nexus_audit_write_failures_total").increment(1);
            tracing::error!(%error, "audit failed; no further action will run");
        })
    }
}
