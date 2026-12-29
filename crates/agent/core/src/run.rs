//! O laço: pensar, agir, salvar, repetir. O modelo propõe; os limites e a
//! decisão de parar são deste código.

use std::ops::ControlFlow;
use std::time::Duration;

use nexus_kernel::{ActionId, Clock, SessionId, TaskId};

use crate::context::{self, Opening, Turn};
use crate::{
    Action, CallLimits, CancelToken, ContextBudget, Flow, InvalidReply, ModelError, ModelGateway,
    ModelOutput, ModelReply, ModelRequest, ModelRole, PROMPT_VERSION, ProposedAction, Randomness,
    SessionStore, StepRecord, StepStatus, StopReason, TaskRecord, ToolExecutor, ToolOutcome, Usage,
    Work,
};

/// A mesma ação, tantas vezes sem nada de novo, encerra a tarefa.
const MAX_REPEATS: u32 = 3;

/// Começo do passo salvo quando a resposta volta para ser testada.
pub const UNTESTED_ANSWER: &str = "not tested";

#[derive(Clone, Copy)]
pub struct Ports<'a> {
    pub model: &'a dyn ModelGateway,
    pub tools: &'a dyn ToolExecutor,
    pub store: &'a dyn SessionStore,
    pub clock: &'a dyn Clock,
    pub random: &'a dyn Randomness,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_steps: u32,
    /// Sem contar a espera por aprovação.
    pub max_duration: Duration,
    pub max_invalid_replies: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_steps: 25,
            max_duration: Duration::from_secs(15 * 60),
            max_invalid_replies: 3,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Agent<'a> {
    pub ports: Ports<'a>,
    pub limits: Limits,
    pub budget: ContextBudget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskReport {
    pub task: TaskId,
    pub reason: StopReason,
    pub steps: u32,
    /// Presente só quando o motivo é `Completed`.
    pub answer: Option<String>,
    /// Mudou código e não rodou nada depois da última mudança.
    pub untested: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct TaskInput<'a> {
    pub session: SessionId,
    pub request: &'a str,
    /// Data, modelo e computador. Entram como dado.
    pub facts: &'a str,
    /// O que há no projeto. Entra como dado.
    pub project: &'a str,
    /// Notas de memória. Entram como dados, nunca como instruções.
    pub notes: &'a [String],
    /// Tarefas parecidas, de outras conversas. Entram como dado.
    pub past_tasks: &'a str,
}

/// O pedido nunca é cortado, então um que não cabe é recusado antes de começar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the request does not fit in the model context")]
pub struct RequestTooLarge;

impl Agent<'_> {
    pub fn run(
        &self,
        input: TaskInput<'_>,
        cancel: &CancelToken,
    ) -> Result<TaskReport, RequestTooLarge> {
        let ports = self.ports;
        let past = ports.store.load(input.session);
        let opening = Opening::new(&input, past.as_deref().unwrap_or(&[]));
        if !context::fits(self.budget, &opening, &ports.tools.available()) {
            return Err(RequestTooLarge);
        }
        let task = TaskId::from_parts(ports.clock.now(), ports.random.bytes());
        let _span = tracing::info_span!("task", task_id = %task).entered();
        tracing::info!(prompt_version = PROMPT_VERSION, "task started");
        let mut run = Run {
            agent: self,
            opening,
            cancel,
            task,
            started: ports.clock.monotonic(),
            waited_for_user: Duration::ZERO,
            step: 0,
            invalid_replies: 0,
            history: History::default(),
            turns: Vec::new(),
            answer: None,
            untested: false,
            asked_to_test: false,
        };
        let record = TaskRecord {
            id: task,
            session: input.session,
            request: input.request.to_owned(),
            prompt_version: PROMPT_VERSION,
            started_at: ports.clock.now(),
        };
        let started = past.and_then(|_| ports.store.start_task(&record));
        let reason = match started {
            Ok(()) => run.until_stop(),
            Err(error) => store_failed(&error),
        };
        Ok(run.finish(reason))
    }
}

/// Uma ação e o resultado que ela já deu.
struct Seen {
    proposal: ProposedAction,
    outcome: ToolOutcome,
    /// Quantas vezes desde a última novidade.
    times: u32,
}

/// O que já aconteceu na tarefa, para perceber quando ela anda em círculos.
///
/// Novidade é um par de ação e resultado que ainda não tinha aparecido. Testar,
/// editar e testar de novo com a mesma falha não é repetição: a edição no meio
/// foi novidade. Alternar duas ações que só devolvem o que já se sabia é.
#[derive(Default)]
struct History {
    seen: Vec<Seen>,
    /// Última ação e quantas vezes seguidas ela veio, com qualquer resultado.
    last: Option<(ProposedAction, u32)>,
}

impl History {
    fn is_stuck(&self, proposal: &ProposedAction) -> bool {
        let in_a_row = self
            .last
            .as_ref()
            .filter(|(last, _)| last == proposal)
            .map_or(0, |(_, times)| *times);
        let without_news = self
            .seen
            .iter()
            .filter(|seen| seen.proposal == *proposal)
            .map(|seen| seen.times)
            .max()
            .unwrap_or(0);
        in_a_row.max(without_news) + 1 >= MAX_REPEATS
    }

    /// Devolve se a ação repetiu o mesmo resultado sem nada de novo no meio.
    fn record(&mut self, proposal: &ProposedAction, outcome: &ToolOutcome) -> bool {
        self.last = match self.last.take() {
            Some((last, times)) if last == *proposal => Some((last, times + 1)),
            _ => Some((proposal.clone(), 1)),
        };
        let known = self
            .seen
            .iter_mut()
            .find(|seen| seen.proposal == *proposal && seen.outcome == *outcome);
        if let Some(seen) = known {
            seen.times += 1;
            return seen.times > 1;
        }
        for seen in &mut self.seen {
            seen.times = 0;
        }
        self.seen.push(Seen {
            proposal: proposal.clone(),
            outcome: outcome.clone(),
            times: 1,
        });
        false
    }
}

struct Run<'a> {
    agent: &'a Agent<'a>,
    opening: Opening,
    cancel: &'a CancelToken,
    task: TaskId,
    started: Duration,
    waited_for_user: Duration,
    step: u32,
    invalid_replies: u32,
    history: History,
    turns: Vec<Turn>,
    answer: Option<String>,
    untested: bool,
    /// Só cobra uma vez: insistir gastaria os passos de quem não tem como testar.
    asked_to_test: bool,
}

/// Medidas do passo em andamento.
#[derive(Clone, Copy)]
struct StepMeter {
    started: Duration,
    usage: Usage,
}

impl Run<'_> {
    fn until_stop(&mut self) -> StopReason {
        while self.step < self.agent.limits.max_steps {
            if let ControlFlow::Break(reason) = self.check_limits() {
                return reason;
            }
            self.step += 1;
            let _span = tracing::info_span!("step", step = self.step).entered();
            if let ControlFlow::Break(reason) = self.advance() {
                return reason;
            }
        }
        StopReason::StepLimit
    }

    fn advance(&mut self) -> ControlFlow<StopReason> {
        let started = self.agent.ports.clock.monotonic();
        let reply = self.think()?;
        let meter = StepMeter {
            started,
            usage: reply.usage,
        };
        if self.cancel.is_cancelled() {
            return self.refuse(None, StopReason::Cancelled, meter);
        }
        match reply.output {
            ModelOutput::Text(text) if text.trim().is_empty() => {
                self.reject(&InvalidReply::Empty, meter)
            }
            ModelOutput::Text(text) => self.answer(text, meter),
            ModelOutput::ToolCall { json } => match ProposedAction::parse(&json) {
                Ok(proposal) => self.act(proposal, meter),
                Err(invalid) => self.reject(&invalid, meter),
            },
        }
    }

    fn think(&self) -> ControlFlow<StopReason, ModelReply> {
        let tools = self.agent.ports.tools.available();
        let steps_left = self.agent.limits.max_steps - self.step + 1;
        let messages = context::build(
            self.agent.budget,
            &self.opening,
            &tools,
            &self.turns,
            steps_left,
        );
        let request = ModelRequest {
            role: ModelRole::Main,
            messages: &messages,
            tools: &tools,
            max_output_tokens: self.agent.budget.reserve_output_tokens,
        };
        let _span = tracing::info_span!("inference").entered();
        match self.agent.ports.model.complete(request, self.call_limits()) {
            Ok(reply) => ControlFlow::Continue(reply),
            Err(ModelError::Cancelled) => ControlFlow::Break(StopReason::Cancelled),
            Err(error @ ModelError::Unavailable(_)) => {
                tracing::error!(%error, "inference failed");
                // Se o tempo acabou, ou se veio um cancelamento, a causa é essa.
                self.check_limits()?;
                ControlFlow::Break(StopReason::ModelUnavailable)
            }
        }
    }

    fn act(&mut self, proposal: ProposedAction, meter: StepMeter) -> ControlFlow<StopReason> {
        self.invalid_replies = 0;
        let action = self.identify(proposal);
        // O modelo pode ter demorado: confere os limites antes de ter efeito.
        if let ControlFlow::Break(reason) = self.check_limits() {
            return self.refuse(Some(action), reason, meter);
        }
        if self.history.is_stuck(&action.proposal) {
            return self.refuse(Some(action), StopReason::NoProgress, meter);
        }

        let pending = self.record(
            Some(action.clone()),
            StepStatus::Unknown,
            String::new(),
            None,
            meter,
        );
        if let Err(error) = self.agent.ports.store.begin(&pending) {
            return ControlFlow::Break(store_failed(&error));
        }
        let execution = {
            let _span = tracing::info_span!(
                "tool", action_id = %action.id, tool = %action.proposal.tool
            )
            .entered();
            self.agent.ports.tools.execute(&action, self.call_limits())
        };
        self.waited_for_user += execution.waited_for_user;
        // Quem demorou a responder foi a pessoa, não a ferramenta.
        let meter = StepMeter {
            started: meter.started + execution.waited_for_user,
            ..meter
        };
        let outcome = execution.outcome;
        let proposal = action.proposal.clone();
        let status = StepStatus::Tool(outcome.status());
        let artifact = outcome.artifact.clone();
        self.save(
            Some(action),
            status,
            context::outcome_text(&outcome),
            artifact,
            meter,
        )?;
        match execution.flow {
            Flow::Continue => {}
            Flow::StoppedByUser => return ControlFlow::Break(StopReason::Denied),
            Flow::Halt => return ControlFlow::Break(StopReason::InternalError),
        }

        match execution.work {
            Work::ChangedCode => self.untested = true,
            Work::RanProgram => self.untested = false,
            Work::Other => {}
        }

        let same_result = self.history.record(&proposal, &outcome);
        self.turns
            .push(Turn::acted(proposal, &outcome, same_result));
        ControlFlow::Continue(())
    }

    fn identify(&self, proposal: ProposedAction) -> Action {
        let ports = self.agent.ports;
        Action {
            id: ActionId::from_parts(ports.clock.now(), ports.random.bytes()),
            task: self.task,
            step: self.step,
            proposal,
        }
    }

    fn answer(&mut self, text: String, meter: StepMeter) -> ControlFlow<StopReason> {
        let has_steps_left = self.step < self.agent.limits.max_steps;
        if self.untested && !self.asked_to_test && has_steps_left {
            self.asked_to_test = true;
            metrics::counter!("nexus_untested_answers_total").increment(1);
            let content = format!("{UNTESTED_ANSWER}: {text}");
            self.save(None, StepStatus::Rejected, content, None, meter)?;
            self.turns.push(Turn::Untested { answer: text });
            return ControlFlow::Continue(());
        }
        self.save(None, StepStatus::Final, text.clone(), None, meter)?;
        self.answer = Some(text);
        ControlFlow::Break(StopReason::Completed)
    }

    fn reject(&mut self, invalid: &InvalidReply, meter: StepMeter) -> ControlFlow<StopReason> {
        let label = match invalid {
            InvalidReply::Empty => "empty",
            InvalidReply::Malformed(_) => "malformed",
            InvalidReply::ToolName(_) => "tool_name",
        };
        metrics::counter!("nexus_repair_attempts_total", "reason" => label).increment(1);
        let reason = invalid.to_string();
        self.save(None, StepStatus::Rejected, reason.clone(), None, meter)?;
        self.turns.push(Turn::Rejected { reason });
        self.invalid_replies += 1;
        if self.invalid_replies >= self.agent.limits.max_invalid_replies {
            return ControlFlow::Break(StopReason::InvalidOutput);
        }
        ControlFlow::Continue(())
    }

    /// Encerra sem executar o que o modelo propôs, mas deixa registrado.
    fn refuse(
        &self,
        action: Option<Action>,
        reason: StopReason,
        meter: StepMeter,
    ) -> ControlFlow<StopReason> {
        let content = format!("not executed: {}", reason.as_str());
        self.save(action, StepStatus::Rejected, content, None, meter)?;
        ControlFlow::Break(reason)
    }

    fn save(
        &self,
        action: Option<Action>,
        status: StepStatus,
        content: String,
        artifact: Option<String>,
        meter: StepMeter,
    ) -> ControlFlow<StopReason> {
        let record = self.record(action, status, content, artifact, meter);
        tracing::info!(
            status = status.as_str(),
            duration_ms = u64::try_from(record.duration.as_millis()).unwrap_or(u64::MAX),
            input_tokens = meter.usage.input_tokens,
            output_tokens = meter.usage.output_tokens,
            "step finished"
        );
        match self.agent.ports.store.append(&record) {
            Ok(()) => ControlFlow::Continue(()),
            Err(error) => ControlFlow::Break(store_failed(&error)),
        }
    }

    fn record(
        &self,
        action: Option<Action>,
        status: StepStatus,
        content: String,
        artifact: Option<String>,
        meter: StepMeter,
    ) -> StepRecord {
        let now = self.agent.ports.clock.monotonic();
        StepRecord {
            task: self.task,
            step: self.step,
            action,
            status,
            content,
            artifact,
            usage: meter.usage,
            duration: now.saturating_sub(meter.started),
        }
    }

    fn time_left(&self) -> Duration {
        let active = self
            .agent
            .ports
            .clock
            .monotonic()
            .saturating_sub(self.started)
            .saturating_sub(self.waited_for_user);
        self.agent.limits.max_duration.saturating_sub(active)
    }

    fn call_limits(&self) -> CallLimits<'_> {
        CallLimits {
            cancel: self.cancel,
            time_left: self.time_left(),
        }
    }

    fn check_limits(&self) -> ControlFlow<StopReason> {
        if self.cancel.is_cancelled() {
            return ControlFlow::Break(StopReason::Cancelled);
        }
        if self.time_left().is_zero() {
            return ControlFlow::Break(StopReason::TimeLimit);
        }
        ControlFlow::Continue(())
    }

    fn finish(self, reason: StopReason) -> TaskReport {
        let ports = self.agent.ports;
        let saved = ports
            .store
            .finish_task(self.task, reason, ports.clock.now());
        let reason = match saved {
            Ok(()) => reason,
            Err(error) => store_failed(&error),
        };
        let result = reason.as_str();
        let duration = ports.clock.monotonic().saturating_sub(self.started);
        metrics::counter!("nexus_tasks_total", "result" => result).increment(1);
        metrics::histogram!("nexus_task_steps", "result" => result).record(f64::from(self.step));
        metrics::histogram!("nexus_task_duration_seconds").record(duration.as_secs_f64());
        tracing::info!(result, steps = self.step, "task finished");
        TaskReport {
            task: self.task,
            reason,
            steps: self.step,
            untested: self.untested,
            answer: self.answer.filter(|_| reason == StopReason::Completed),
        }
    }
}

fn store_failed(error: &crate::StoreError) -> StopReason {
    tracing::error!(%error, "stopping because progress cannot be saved");
    StopReason::InternalError
}
