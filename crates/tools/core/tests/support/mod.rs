use std::cell::RefCell;
use std::time::Duration;

use jarvis_kernel::{ActionId, Effect, ErrorCode, ManualClock, Timestamp, ToolError};
use jarvis_tools_core::{
    ActionRequest, AuditUnavailable, Authorization, Authorized, Decision, PolicyGuard, RunLimits,
    Tool, ToolCall, ToolDefinition, ToolFailure, ToolOutput, ToolReport, ToolService,
};

pub struct World {
    log: RefCell<Vec<String>>,
    pub decision: Decision,
    pub audit_fails: bool,
    pub tool_fails: bool,
}

struct FakeTool<'a>(&'a World, ToolDefinition);

impl Tool for FakeTool<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.1
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        if arguments == "{}" {
            return Err(ToolError {
                code: ErrorCode::InvalidArguments,
                message: "path is missing".to_owned(),
            });
        }
        if arguments == "tests" {
            return Ok(vec![Effect::ChangeTests]);
        }
        Ok(vec![Effect::ReadPath("a".to_owned())])
    }

    fn run(&self, action: Authorized<'_>, _: RunLimits<'_>) -> Result<ToolOutput, ToolFailure> {
        let entry = format!("run {} {:?}", action.arguments(), action.effects());
        self.0.log.borrow_mut().push(entry);
        if self.0.tool_fails {
            return Err(ToolError {
                code: ErrorCode::NotFound,
                message: "no such file".to_owned(),
            }
            .into());
        }
        Ok(output())
    }
}

impl PolicyGuard for World {
    fn authorize(&self, request: ActionRequest<'_>, _: &dyn Fn() -> bool) -> Authorization {
        let entry = format!("authorize {:?}", request.effects);
        self.log.borrow_mut().push(entry);
        Authorization {
            decision: self.decision,
            waited_for_user: Duration::from_secs(7),
        }
    }

    fn record_result(&self, _: ActionRequest<'_>, succeeded: bool) -> Result<(), AuditUnavailable> {
        self.log.borrow_mut().push(format!("record {succeeded}"));
        if self.audit_fails {
            return Err(AuditUnavailable);
        }
        Ok(())
    }
}

impl World {
    pub const fn new(decision: Decision) -> Self {
        Self {
            log: RefCell::new(Vec::new()),
            decision,
            audit_fails: false,
            tool_fails: false,
        }
    }

    pub fn execute(&self, tool: &str, arguments: &str) -> ToolReport {
        let definition = ToolDefinition {
            name: "read_file".parse().unwrap(),
            description: String::new(),
            input_schema: "{}".to_owned(),
        };
        let service = ToolService {
            tools: vec![Box::new(FakeTool(self, definition))],
            guard: self,
            clock: &ManualClock::new(Timestamp::from_millis(0)),
        };
        let call = ToolCall {
            id: ActionId::from_parts(Timestamp::from_millis(1), [1; 10]),
            tool: tool.parse().unwrap(),
            arguments: arguments.to_owned(),
            arguments_hash: "h".to_owned(),
        };
        let limits = RunLimits {
            is_cancelled: &|| false,
            time_left: Duration::from_secs(1),
        };
        service.execute(&call, limits)
    }

    pub fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }
}

pub fn code(report: &ToolReport) -> ErrorCode {
    report.result.as_ref().unwrap_err().error.code
}

pub fn output() -> ToolOutput {
    ToolOutput {
        text: "conteúdo".to_owned(),
        truncated: true,
        artifact: None,
    }
}
