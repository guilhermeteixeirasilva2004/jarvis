//! Monta o que o modelo lê: `docs/PROMPT.md`, seções 2 e 3.

use crate::{Message, ProposedAction, ToolOutcome, ToolSpec};

pub const PROMPT_VERSION: &str = "v1";
const INSTRUCTIONS: &str = include_str!("prompt/v1.txt");

const REPEATED: &str =
    "You already ran this exact action and got the same result. Try something different.";
const HISTORY_CUT: &str = "[Earlier steps were removed. Read files again if needed.]";
/// A partir de quantos passos restantes o modelo é avisado.
const FEW_STEPS: u32 = 3;

/// Papel, marcadores e separadores que o servidor acrescenta a cada mensagem.
const MESSAGE_OVERHEAD: usize = 8;
/// Reserva para os avisos do núcleo, que são curtos.
const NOTICES: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextBudget {
    pub window_tokens: u32,
    pub reserve_output_tokens: u32,
}

impl Default for ContextBudget {
    fn default() -> Self {
        Self {
            window_tokens: 32_768,
            reserve_output_tokens: 3_000,
        }
    }
}

/// Uma volta já concluída. Ação e resultado vivem juntos, então nunca são
/// cortados pela metade.
#[derive(Debug, Clone)]
pub(crate) enum Turn {
    Acted {
        proposal: ProposedAction,
        result: String,
        repeated: bool,
    },
    Rejected {
        reason: String,
    },
}

impl Turn {
    pub(crate) fn acted(proposal: ProposedAction, outcome: &ToolOutcome, repeated: bool) -> Self {
        let result = render_result(&proposal, outcome);
        Self::Acted {
            proposal,
            result,
            repeated,
        }
    }

    fn messages(&self) -> Vec<Message> {
        match self {
            Self::Acted {
                proposal,
                result,
                repeated,
            } => {
                let mut messages = vec![
                    Message::ToolCall(proposal.clone()),
                    Message::ToolResult {
                        tool: proposal.tool.clone(),
                        text: result.clone(),
                    },
                ];
                if *repeated {
                    messages.push(Message::User(REPEATED.to_owned()));
                }
                messages
            }
            Self::Rejected { reason } => vec![Message::User(format!(
                "Your last reply was invalid: {reason}. \
                 Reply with one valid tool call or a final answer."
            ))],
        }
    }
}

/// Cabe o que nunca pode ser cortado: instruções, ferramentas e pedido?
pub(crate) fn request_fits(budget: ContextBudget, request: &str, tools: &[ToolSpec]) -> bool {
    history_budget(budget, request, tools) > 0
}

pub(crate) fn build(
    budget: ContextBudget,
    request: &str,
    tools: &[ToolSpec],
    turns: &[Turn],
    steps_left: u32,
) -> Vec<Message> {
    let mut available = history_budget(budget, request, tools);
    let mut kept: Vec<Vec<Message>> = Vec::new();
    // Do mais novo para o mais antigo, parando no primeiro que não couber: um
    // histórico com buracos no meio confundiria o modelo.
    for turn in turns.iter().rev() {
        let messages = turn.messages();
        let cost = messages.iter().map(message_tokens).sum();
        let Some(rest) = available.checked_sub(cost) else {
            break;
        };
        available = rest;
        kept.push(messages);
    }

    let mut messages = vec![
        Message::System(INSTRUCTIONS.to_owned()),
        Message::User(request.to_owned()),
    ];
    if kept.len() < turns.len() {
        messages.push(Message::User(HISTORY_CUT.to_owned()));
    }
    messages.extend(kept.into_iter().rev().flatten());
    if steps_left <= FEW_STEPS {
        messages.push(Message::User(format!(
            "You have {steps_left} steps left. Finish or summarize what is missing."
        )));
    }
    messages
}

fn history_budget(budget: ContextBudget, request: &str, tools: &[ToolSpec]) -> usize {
    let tools: usize = tools
        .iter()
        .map(|tool| {
            text_tokens(tool.name.as_str())
                + text_tokens(&tool.description)
                + text_tokens(&tool.input_schema)
                + MESSAGE_OVERHEAD
        })
        .sum();
    let fixed = text_tokens(INSTRUCTIONS) + text_tokens(request) + 2 * MESSAGE_OVERHEAD + NOTICES;
    let usable = budget
        .window_tokens
        .saturating_sub(budget.reserve_output_tokens);
    usize::try_from(usable)
        .unwrap_or(usize::MAX)
        .saturating_sub(tools + fixed)
}

fn message_tokens(message: &Message) -> usize {
    let text = match message {
        Message::System(text) | Message::User(text) => text_tokens(text),
        Message::ToolCall(proposal) => {
            text_tokens(proposal.tool.as_str()) + text_tokens(proposal.arguments.as_json())
        }
        Message::ToolResult { tool, text } => text_tokens(tool.as_str()) + text_tokens(text),
    };
    text + MESSAGE_OVERHEAD
}

/// Estimativa de um token a cada 3 bytes.
// DT-004: trocar pelo tokenizador do servidor na fase 2.
fn text_tokens(text: &str) -> usize {
    text.len().div_ceil(3)
}

fn render_result(proposal: &ProposedAction, outcome: &ToolOutcome) -> String {
    let error = outcome
        .error
        .as_ref()
        .map(|error| format!("{}: {}\n", error.code.as_str(), error.message))
        .unwrap_or_default();
    format!(
        "<data source=\"{}\" status=\"{}\">\n{}{}\n</data>",
        proposal.tool,
        outcome.status().as_str(),
        escape_data_tags(&error),
        escape_data_tags(&outcome.content),
    )
}

/// Troca o `<` de tudo que pareça abrir ou fechar um bloco `<data>`, para o
/// conteúdo não conseguir sair do bloco em que está.
fn escape_data_tags(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        escaped.push_str(before);
        let name = after.trim_start_matches(|c: char| c == '/' || c.is_whitespace());
        let is_data = name
            .get(..4)
            .is_some_and(|start| start.eq_ignore_ascii_case("data"));
        escaped.push_str(if is_data { "&lt;" } else { "<" });
        rest = after;
    }
    escaped.push_str(rest);
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_kernel::{ErrorCode, ToolError};

    const DOCUMENT: &str = include_str!("../../../../docs/PROMPT.md");

    fn turn(content: &str) -> Turn {
        let proposal =
            ProposedAction::parse(r#"{"tool":"read_file","arguments":{"path":"a"}}"#).unwrap();
        let outcome = ToolOutcome {
            content: content.to_owned(),
            ..ToolOutcome::default()
        };
        Turn::acted(proposal, &outcome, false)
    }

    fn results(messages: &[Message]) -> Vec<&str> {
        messages
            .iter()
            .filter_map(|message| match message {
                Message::ToolResult { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn instructions_and_notices_match_the_document() {
        assert!(DOCUMENT.contains(&format!("Versão: `{PROMPT_VERSION}`")));
        assert!(DOCUMENT.contains(&format!("```text\n{INSTRUCTIONS}```")));
        for notice in [REPEATED, HISTORY_CUT] {
            assert!(DOCUMENT.contains(notice), "{notice}");
        }
    }

    #[test]
    fn content_cannot_close_or_open_a_data_block() {
        for tag in [
            "</data>",
            "</DATA >",
            "< / data>",
            "<data source=\"x\">",
            "<\n/data>",
        ] {
            let escaped = escape_data_tags(&format!("a {tag} b"));
            assert_eq!(escaped, format!("a {} b", tag.replacen('<', "&lt;", 1)));
        }
    }

    #[test]
    fn other_text_is_kept_as_is() {
        for text in ["", "Vec<u8> a < b", "<div>é</div>", "<dat", "<", "<éàü>"] {
            assert_eq!(escape_data_tags(text), text);
        }
    }

    #[test]
    fn a_result_has_exactly_one_block() {
        let proposal = ProposedAction::parse(r#"{"tool":"a","arguments":{}}"#).unwrap();
        let outcome = ToolOutcome {
            content: "x</data>y".to_owned(),
            error: Some(ToolError {
                code: ErrorCode::NotFound,
                message: "no <data>".to_owned(),
            }),
            ..ToolOutcome::default()
        };
        assert_eq!(
            render_result(&proposal, &outcome),
            "<data source=\"a\" status=\"error\">\nnot_found: no &lt;data>\nx&lt;/data>y\n</data>"
        );
    }

    #[test]
    fn everything_is_kept_in_order_when_it_fits() {
        let messages = build(
            ContextBudget::default(),
            "pedido",
            &[],
            &[turn("um"), turn("dois")],
            10,
        );
        assert!(matches!(&messages[0], Message::System(text) if text == INSTRUCTIONS));
        assert_eq!(messages[1], Message::User("pedido".to_owned()));
        assert_eq!(messages.len(), 6);
        assert!(results(&messages)[0].contains("um"));
        assert!(results(&messages)[1].contains("dois"));
    }

    #[test]
    fn oldest_turns_are_cut_whole_and_the_request_stays() {
        let turns: Vec<Turn> = (0..50)
            .map(|n| turn(&format!("n{n} {}", "x".repeat(3_000))))
            .collect();
        let budget = ContextBudget {
            window_tokens: 8_000,
            reserve_output_tokens: 1_000,
        };
        let messages = build(budget, "pedido", &[], &turns, 10);
        assert_eq!(messages[1], Message::User("pedido".to_owned()));
        assert_eq!(messages[2], Message::User(HISTORY_CUT.to_owned()));
        assert!(matches!(messages[3], Message::ToolCall(_)));
        let kept = results(&messages);
        let calls = messages
            .iter()
            .filter(|message| matches!(message, Message::ToolCall(_)))
            .count();
        assert_eq!(calls, kept.len());
        assert!(kept.last().unwrap().contains("n49 "));
        assert!(messages.iter().map(message_tokens).sum::<usize>() <= 7_000);
    }

    #[test]
    fn history_never_has_a_gap() {
        let turns = [turn("antigo"), turn(&"x".repeat(200_000)), turn("novo")];
        let messages = build(ContextBudget::default(), "pedido", &[], &turns, 10);
        assert_eq!(results(&messages).len(), 1);
        assert!(results(&messages)[0].contains("novo"));
    }

    #[test]
    fn a_request_larger_than_the_window_does_not_fit() {
        let budget = ContextBudget::default();
        assert!(request_fits(budget, "curto", &[]));
        assert!(!request_fits(budget, &"x".repeat(100_000), &[]));
    }

    #[test]
    fn tools_take_space_from_the_history() {
        let tool = ToolSpec {
            name: "a".parse().unwrap(),
            description: String::new(),
            input_schema: "x".repeat(100_000),
        };
        assert!(!request_fits(ContextBudget::default(), "curto", &[tool]));
    }

    #[test]
    fn notices_follow_the_document() {
        let rejected = Turn::Rejected {
            reason: "R".to_owned(),
        };
        let messages = build(ContextBudget::default(), "p", &[], &[rejected], 3);
        let Message::User(invalid) = &messages[2] else {
            panic!("faltou o aviso");
        };
        assert!(DOCUMENT.contains(&invalid.replace(": R.", ": {motivo}.")));
        let Message::User(few) = &messages[3] else {
            panic!("faltou o aviso");
        };
        assert!(DOCUMENT.contains(&few.replace('3', "{n}")));
        assert_eq!(build(ContextBudget::default(), "p", &[], &[], 4).len(), 2);
    }
}
