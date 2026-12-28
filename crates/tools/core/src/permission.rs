use std::time::Duration;

use jarvis_kernel::{ActionId, Effect};

use crate::ToolCall;

pub(crate) const VALIDITY: Duration = Duration::from_secs(60);

/// Autorização para uma única ação, a que foi mostrada. Não pode ser copiada,
/// salva nem criada fora deste crate, e é consumida ao ser usada.
#[derive(Debug)]
pub(crate) struct Permission {
    action: ActionId,
    arguments_hash: String,
    expires_at: Duration,
}

/// A ação já autorizada. É por aqui que a ferramenta recebe os argumentos.
///
/// Não há como criar uma fora deste crate, então executar sem autorização não
/// compila:
///
/// ```compile_fail,E0451
/// # fn demo(call: &jarvis_tools_core::ToolCall) {
/// let forged = jarvis_tools_core::Authorized { call, effects: &[] };
/// # }
/// ```
///
/// Nem como guardar uma cópia para usar de novo:
///
/// ```compile_fail,E0599
/// # fn demo(action: jarvis_tools_core::Authorized<'_>) {
/// let copy = action.clone();
/// # }
/// ```
#[derive(Debug)]
pub struct Authorized<'a> {
    call: &'a ToolCall,
    effects: &'a [Effect],
}

impl Authorized<'_> {
    #[must_use]
    pub const fn id(&self) -> ActionId {
        self.call.id
    }

    #[must_use]
    pub fn arguments(&self) -> &str {
        &self.call.arguments
    }

    /// O que a política autorizou. A ferramenta usa estes caminhos, e não os
    /// dos argumentos, para agir exatamente sobre o que foi decidido.
    #[must_use]
    pub const fn effects(&self) -> &[Effect] {
        self.effects
    }
}

impl Permission {
    /// `now` é o relógio monotônico.
    pub(crate) fn issue(call: &ToolCall, now: Duration) -> Self {
        Self {
            action: call.id,
            arguments_hash: call.arguments_hash.clone(),
            expires_at: now + VALIDITY,
        }
    }

    /// Consome a permissão. `None` se venceu ou se é de outra ação.
    pub(crate) fn redeem<'a>(
        self,
        call: &'a ToolCall,
        effects: &'a [Effect],
        now: Duration,
    ) -> Option<Authorized<'a>> {
        let matches = self.action == call.id && self.arguments_hash == call.arguments_hash;
        (matches && now < self.expires_at).then_some(Authorized { call, effects })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_kernel::Timestamp;

    fn call(id: u8, hash: &str) -> ToolCall {
        ToolCall {
            id: ActionId::from_parts(Timestamp::from_millis(1), [id; 10]),
            tool: "a".parse().unwrap(),
            arguments: "{}".to_owned(),
            arguments_hash: hash.to_owned(),
        }
    }

    #[test]
    fn works_only_for_the_same_action_with_the_same_arguments() {
        let now = Duration::from_secs(100);
        let shown = call(1, "h1");
        let redeemed = Permission::issue(&shown, now).redeem(&shown, &[], now);
        assert!(redeemed.is_some_and(|action| action.id() == shown.id));
        for other in [call(2, "h1"), call(1, "h2")] {
            assert!(
                Permission::issue(&shown, now)
                    .redeem(&other, &[], now)
                    .is_none()
            );
        }
    }

    #[test]
    fn expires_after_sixty_seconds() {
        let shown = call(1, "h1");
        let at = |seconds| {
            Permission::issue(&shown, Duration::ZERO)
                .redeem(&shown, &[], Duration::from_secs(seconds))
                .is_some()
        };
        assert!(at(59));
        assert!(!at(60));
    }
}
