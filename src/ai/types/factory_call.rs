//! The factory tools' arguments (M54 10c). None of them answers a park: only a
//! person does.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai::tools::lenient_flag;

/// One factory tool call, named on the wire by its tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FactoryCall {
    /// Every project, or one project's runs and what they wait on.
    #[serde(rename = "factory_status")]
    Status {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
    },
    /// Makes a new project, or an existing repository one. Always asked.
    #[serde(rename = "factory_setup")]
    Setup {
        directory: String,
        #[serde(default, deserialize_with = "lenient_flag")]
        new: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preset: Option<String>,
    },
    /// Starts a run for a milestone or from a goal. Always asked.
    #[serde(rename = "factory_start")]
    Start {
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        milestone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        goal: Option<String>,
    },
}

impl FactoryCall {
    /// The call of the tool `name`. `None` for another tool, or for arguments
    /// that do not fit.
    pub fn parse(name: &str, args: Value) -> Option<Self> {
        serde_json::from_value(json!({ name: args })).ok()
    }

    pub fn tool_name(&self) -> &'static str {
        match self {
            FactoryCall::Status { .. } => "factory_status",
            FactoryCall::Setup { .. } => "factory_setup",
            FactoryCall::Start { .. } => "factory_start",
        }
    }

    pub fn arguments(&self) -> Value {
        let mut whole = serde_json::to_value(self).unwrap_or_default();
        whole[self.tool_name()].take()
    }

    pub fn summary(&self) -> String {
        match self {
            FactoryCall::Status { project } => project.clone().unwrap_or_default(),
            FactoryCall::Setup { directory, .. } => directory.clone(),
            FactoryCall::Start {
                project,
                milestone,
                goal,
            } => {
                let aim = goal.as_ref().or(milestone.as_ref());
                let aim = aim.map_or("", |aim| crate::util::truncate_chars(aim, 60));
                format!("{project} {aim}").trim_end().to_string()
            }
        }
    }
}
