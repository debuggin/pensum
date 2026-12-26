//! Gates: what a task must carry before it may leave a state.

use crate::config::{Config, GateDefinition, GateEnforcement};
use crate::db::Database;
use crate::error::{ErrorCode, ToolError};
use crate::types::Task;
use anyhow::Result;
use std::collections::HashSet;

/// What was let through although a gate was not met.
#[derive(Debug, Default)]
pub struct Passed {
    /// Told to whoever makes the change.
    pub warnings: Vec<String>,
    /// Kept in the history: gates that were in the way and were forced.
    pub skipped: Vec<String>,
}

/// Refuses to let a task leave its state while a gate in its way is not met.
pub fn check_exit(db: &Database, config: &Config, task: &Task, force: bool) -> Result<Passed> {
    let mut passed = Passed::default();
    let gates = config.exit_gates(&task.status, &task.tags);
    if gates.is_empty() {
        return Ok(passed);
    }
    let carried: HashSet<String> = db
        .get_attachments(&task.id)?
        .into_iter()
        .map(|a| a.attachment_type)
        .collect();
    let missing = |level: GateEnforcement| -> Vec<&GateDefinition> {
        gates
            .iter()
            .filter(|g| g.enforcement == level && !carried.contains(&g.gate_type))
            .copied()
            .collect()
    };
    let rejecting = missing(GateEnforcement::Reject);
    if !rejecting.is_empty() {
        return Err(refusal(task, &rejecting, "These gates cannot be forced.").into());
    }
    let warning = missing(GateEnforcement::Warn);
    if !warning.is_empty() {
        if !force {
            return Err(refusal(
                task,
                &warning,
                "Or pass force=true with a reason to go on without them.",
            )
            .into());
        }
        passed.skipped = names(&warning);
        passed.warnings.push(format!(
            "Went on without these gates (force=true): {}",
            passed.skipped.join(", ")
        ));
    }
    let optional = missing(GateEnforcement::Allow);
    if !optional.is_empty() {
        passed.warnings.push(format!(
            "Optional gates not met: {}",
            names(&optional).join(", ")
        ));
    }
    Ok(passed)
}

fn names(gates: &[&GateDefinition]) -> Vec<String> {
    gates
        .iter()
        .map(|g| format!("{} ({})", g.gate_type, g.description))
        .collect()
}

fn refusal(task: &Task, gates: &[&GateDefinition], advice: &str) -> ToolError {
    let calls: Vec<String> = gates
        .iter()
        .map(|g| {
            format!(
                "attach(task=\"{}\", type=\"{}\", content=\"...\")",
                task.id, g.gate_type
            )
        })
        .collect();
    ToolError::new(
        ErrorCode::GatesNotSatisfied,
        format!(
            "Cannot leave '{}', gates not met: {}",
            task.status,
            names(gates).join(", ")
        ),
    )
    .with_suggestion(format!(
        "Attach what is missing: {}. {advice}",
        calls.join("; ")
    ))
}
