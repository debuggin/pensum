//! The settings: one file, checked when the server starts.
//!
//! The defaults stand in `config/pensum.yaml`, which is built into the program. A file named in
//! `PENSUM_CONFIG_PATH` replaces the sections it contains.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const BUILT_IN: &str = include_str!("../config/pensum.yaml");

/// Names the file with the settings that differ from the built-in ones.
pub const CONFIG_PATH_VAR: &str = "PENSUM_CONFIG_PATH";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub db_path: PathBuf,
    pub media_dir: PathBuf,
    pub export_dir: PathBuf,
    pub states: StatesConfig,
    pub dependencies: DependenciesConfig,
    pub gates: BTreeMap<String, Vec<GateDefinition>>,
    pub attachments: AttachmentsConfig,
}

impl Default for Config {
    fn default() -> Self {
        serde_yaml::from_str(BUILT_IN).expect("the built-in settings are valid")
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        match std::env::var_os(CONFIG_PATH_VAR) {
            Some(path) => Self::from_file(Path::new(&path)),
            None => Ok(Self::default()),
        }
    }

    pub fn from_file(path: &Path) -> Result<Self> {
        let named = || format!("settings file {}", path.display());
        let own: serde_yaml::Mapping =
            serde_yaml::from_str(&std::fs::read_to_string(path).with_context(named)?)
                .with_context(named)?;
        let mut all: serde_yaml::Mapping = serde_yaml::from_str(BUILT_IN)?;
        all.extend(own);
        let config: Self =
            serde_yaml::from_value(serde_yaml::Value::Mapping(all)).with_context(named)?;
        config.validate().with_context(named)?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        self.states.validate()?;
        self.dependencies.validate()?;
        for key in self.gates.keys() {
            match key.split_once(':') {
                Some(("status", state)) if self.states.is_valid_state(state) => {}
                Some(("tag", tag)) if !tag.is_empty() => {}
                _ => bail!("gate '{key}' is neither status:<defined state> nor tag:<tag>"),
            }
        }
        Ok(())
    }

    /// The gates a task has to pass to leave its state.
    pub fn exit_gates(&self, status: &str, tags: &[String]) -> Vec<&GateDefinition> {
        std::iter::once(format!("status:{status}"))
            .chain(tags.iter().map(|tag| format!("tag:{tag}")))
            .filter_map(|key| self.gates.get(&key))
            .flatten()
            .collect()
    }
}

/// The states of a task and the ways between them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatesConfig {
    /// The state of a new task.
    pub initial: String,
    /// The state a task goes back to when its worker disconnects.
    pub disconnect_state: String,
    /// The states in which a task is not done: what waits for it cannot start.
    pub blocking_states: Vec<String>,
    pub definitions: BTreeMap<String, StateDefinition>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateDefinition {
    /// The states a task may go to next.
    pub exits: Vec<String>,
    /// Whether a worker holds the task in this state.
    #[serde(default)]
    pub timed: bool,
}

impl StatesConfig {
    pub fn is_valid_state(&self, state: &str) -> bool {
        self.definitions.contains_key(state)
    }

    pub fn is_valid_transition(&self, from: &str, to: &str) -> bool {
        self.exits(from).iter().any(|exit| exit == to)
    }

    pub fn is_timed_state(&self, state: &str) -> bool {
        self.definitions.get(state).is_some_and(|d| d.timed)
    }

    /// A final state has no exits.
    pub fn is_terminal_state(&self, state: &str) -> bool {
        self.definitions
            .get(state)
            .is_some_and(|d| d.exits.is_empty())
    }

    pub fn is_blocking_state(&self, state: &str) -> bool {
        self.blocking_states.iter().any(|s| s == state)
    }

    pub fn state_names(&self) -> Vec<&str> {
        self.definitions.keys().map(String::as_str).collect()
    }

    pub fn exits(&self, state: &str) -> &[String] {
        self.definitions.get(state).map_or(&[], |d| &d.exits)
    }

    pub fn timed_state_names(&self) -> Vec<&str> {
        self.names_where(|d| d.timed)
    }

    pub fn untimed_state_names(&self) -> Vec<&str> {
        self.names_where(|d| !d.timed)
    }

    fn names_where(&self, wanted: impl Fn(&StateDefinition) -> bool) -> Vec<&str> {
        self.definitions
            .iter()
            .filter(|(_, d)| wanted(d))
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// The state a claim leads to: the first exit of the initial state in which a worker holds the task.
    pub fn claim_state(&self) -> Result<&str> {
        self.exits(&self.initial)
            .iter()
            .find(|exit| self.is_timed_state(exit))
            .map(String::as_str)
            .ok_or_else(|| {
                anyhow!(
                    "no timed state can be reached from the initial state '{}', so nothing could be claimed",
                    self.initial
                )
            })
    }

    pub fn validate(&self) -> Result<()> {
        let exits = self.definitions.values().flat_map(|d| &d.exits);
        for state in [&self.initial, &self.disconnect_state]
            .into_iter()
            .chain(&self.blocking_states)
            .chain(exits)
        {
            if !self.is_valid_state(state) {
                bail!("state '{state}' is named but not defined");
            }
        }
        if self.is_timed_state(&self.disconnect_state) {
            bail!(
                "disconnect_state '{}' must not be a timed state",
                self.disconnect_state
            );
        }
        self.claim_state()?;
        Ok(())
    }
}

/// The types of links between tasks.
#[derive(Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct DependenciesConfig {
    pub definitions: BTreeMap<String, DependencyDefinition>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DependencyDefinition {
    pub display: DependencyDisplay,
    pub blocks: BlockTarget,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyDisplay {
    /// Between tasks of the same level.
    Horizontal,
    /// From a parent to its child.
    Vertical,
}

/// What a link holds up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockTarget {
    None,
    Start,
    Completion,
}

impl DependenciesConfig {
    pub fn get_definition(&self, dep_type: &str) -> Result<&DependencyDefinition> {
        self.definitions.get(dep_type).ok_or_else(|| {
            anyhow!(
                "Invalid dependency type '{}'. Valid types: {:?}",
                dep_type,
                self.dep_type_names()
            )
        })
    }

    /// The types that keep the second task from starting.
    pub fn start_blocking_types(&self) -> Vec<&str> {
        self.names_where(|d| d.blocks == BlockTarget::Start)
    }

    pub fn vertical_types(&self) -> Vec<&str> {
        self.names_where(|d| d.display == DependencyDisplay::Vertical)
    }

    pub fn dep_type_names(&self) -> Vec<&str> {
        self.names_where(|_| true)
    }

    fn names_where(&self, wanted: impl Fn(&DependencyDefinition) -> bool) -> Vec<&str> {
        self.definitions
            .iter()
            .filter(|(_, d)| wanted(d))
            .map(|(name, _)| name.as_str())
            .collect()
    }

    pub fn validate(&self) -> Result<()> {
        if self.start_blocking_types().is_empty() {
            bail!("no dependency type blocks the start of a task");
        }
        for name in ["blocks", "contains"] {
            self.get_definition(name)?;
        }
        Ok(())
    }
}

/// Something a task must carry before it may leave a state: an attachment of this type.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateDefinition {
    #[serde(rename = "type")]
    pub gate_type: String,
    #[serde(default)]
    pub enforcement: GateEnforcement,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GateEnforcement {
    /// Only told, never in the way.
    Allow,
    /// In the way unless the change is forced.
    #[default]
    Warn,
    /// Always in the way.
    Reject,
}

/// What happens with an attachment type the settings do not list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownKeyBehavior {
    Allow,
    Warn,
    Reject,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentsConfig {
    pub unknown_key: UnknownKeyBehavior,
    pub definitions: BTreeMap<String, AttachmentKeyDefinition>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentKeyDefinition {
    pub mime: String,
    #[serde(default)]
    pub mode: AttachmentMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentMode {
    /// Add one more.
    #[default]
    Append,
    /// Take the earlier ones of the type away first.
    Replace,
}

impl AttachmentsConfig {
    /// The MIME type and mode for an attachment of this type.
    pub fn defaults_for(&self, key: &str) -> (&str, AttachmentMode) {
        self.definitions
            .get(key)
            .map_or(("text/plain", AttachmentMode::Append), |d| {
                (d.mime.as_str(), d.mode)
            })
    }

    /// Refuses a type that is not listed, or returns the warning to give, as the settings say.
    pub fn check_type(&self, key: &str) -> Result<Option<String>> {
        if self.definitions.contains_key(key) {
            return Ok(None);
        }
        match self.unknown_key {
            UnknownKeyBehavior::Allow => Ok(None),
            UnknownKeyBehavior::Warn => Ok(Some(format!("Unknown attachment type '{key}'"))),
            UnknownKeyBehavior::Reject => bail!(
                "Unknown attachment type '{key}'. Known types: {:?}",
                self.definitions.keys().collect::<Vec<_>>()
            ),
        }
    }
}
