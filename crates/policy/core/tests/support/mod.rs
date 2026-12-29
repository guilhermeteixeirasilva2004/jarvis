use std::cell::{Cell, RefCell};
use std::time::Duration;

use jarvis_kernel::{ActionId, Effect, ManualClock, Timestamp, ToolName};
use jarvis_policy_core::{
    ActionView, Answer, ApprovalPrompt, ApprovalRequest, AuditError, AuditEvent, AuditLog, Policy,
    Rules, Undo, Verdict,
};

pub struct World {
    clock: ManualClock,
    answer: Answer,
    asked: Cell<usize>,
    questions: RefCell<Vec<(String, Undo)>>,
    events: RefCell<Vec<String>>,
    writes: Cell<usize>,
    pub audit_fails: bool,
    pub fails_only_at: Option<usize>,
}

impl ApprovalPrompt for World {
    fn ask(&self, request: ApprovalRequest<'_>, _: &dyn Fn() -> bool) -> Answer {
        self.asked.set(self.asked.get() + 1);
        self.questions
            .borrow_mut()
            .push((request.effects.join("; "), request.undo));
        self.clock.advance(Duration::from_secs(9));
        self.answer
    }
}

impl AuditLog for World {
    fn append(&self, event: &AuditEvent) -> Result<(), AuditError> {
        self.writes.set(self.writes.get() + 1);
        if self.audit_fails || self.fails_only_at == Some(self.writes.get()) {
            return Err(AuditError("disco cheio".to_owned()));
        }
        self.events.borrow_mut().push(format!(
            "{} {} {}",
            event.kind.as_str(),
            event.risk.as_str(),
            event.decided_by.as_str()
        ));
        Ok(())
    }
}

pub fn run(program: &str, args: &[&str]) -> Effect {
    Effect::RunProgram {
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
    }
}

impl World {
    pub const fn new(answer: Answer) -> Self {
        Self {
            clock: ManualClock::new(Timestamp::from_millis(0)),
            answer,
            asked: Cell::new(0),
            questions: RefCell::new(Vec::new()),
            events: RefCell::new(Vec::new()),
            writes: Cell::new(0),
            audit_fails: false,
            fails_only_at: None,
        }
    }

    fn policy(&self) -> Policy<'_> {
        let rules = Rules {
            workspace: "/home/u/p".to_owned(),
            home: "/home/u".to_owned(),
            server_tools: std::collections::BTreeMap::new(),
            allowed_programs: vec!["cargo".to_owned(), "git".to_owned()],
        };
        Policy::new(rules, self, self, &self.clock)
    }

    fn ask(policy: &Policy<'_>, effect: &Effect) -> (Verdict, Duration) {
        let tool: ToolName = "a".parse().unwrap();
        let view = ActionView {
            id: ActionId::from_parts(Timestamp::from_millis(1), [1; 10]),
            tool: &tool,
            arguments: "{}",
            arguments_hash: "h",
            effects: std::slice::from_ref(effect),
        };
        policy.authorize(view, &|| false)
    }

    pub fn authorize(&self, effect: Effect) -> Verdict {
        Self::ask(&self.policy(), &effect).0
    }

    pub fn authorize_twice(&self, effect: Effect) -> [Verdict; 2] {
        let policy = self.policy();
        [Self::ask(&policy, &effect).0, Self::ask(&policy, &effect).0]
    }

    pub fn wait_for(&self, effect: Effect) -> Duration {
        Self::ask(&self.policy(), &effect).1
    }

    pub fn questions(&self) -> Vec<(String, Undo)> {
        self.questions.borrow().clone()
    }

    pub fn asked(&self) -> usize {
        self.asked.get()
    }

    pub fn events(&self) -> Vec<String> {
        self.events.borrow().clone()
    }
}
