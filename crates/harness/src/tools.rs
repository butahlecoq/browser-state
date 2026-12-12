//! One declaration per MCP tool: name and accepted arguments.
//!
//! The catalog and the runtime argument check read this table, so a tool
//! cannot advertise one shape and silently accept another.

use serde_json::Value;

/// One tool's name and accepted top-level arguments.
#[derive(Clone, Copy, Debug)]
pub struct ToolDeclaration {
    /// Tool name.
    pub name: &'static str,
    /// Accepted argument names.
    pub arguments: &'static [&'static str],
}

const NONE: &[&str] = &[];

/// State-first tools.
pub const STATE_TOOLS: &[ToolDeclaration] = &[
    ToolDeclaration {
        name: "state_navigate",
        arguments: &["url", "compact", "cap"],
    },
    ToolDeclaration {
        name: "state_tabs",
        arguments: &["action", "tab", "url"],
    },
    ToolDeclaration {
        name: "state_snapshot",
        arguments: NONE,
    },
    ToolDeclaration {
        name: "state_observe",
        arguments: &["cap", "refresh", "base_observation_id"],
    },
    ToolDeclaration {
        name: "state_scroll",
        arguments: &[
            "state_id",
            "action_id",
            "entity_id",
            "delta_x",
            "delta_y",
            "compact",
            "cap",
        ],
    },
    ToolDeclaration {
        name: "state_expand",
        arguments: &["region", "query", "cursor", "cap"],
    },
    ToolDeclaration {
        name: "state_find",
        arguments: &["role", "name", "region", "action", "cap"],
    },
    ToolDeclaration {
        name: "state_entities",
        arguments: &["region", "query", "entity_ids", "include_fields", "cap"],
    },
    ToolDeclaration {
        name: "state_plan",
        arguments: &["action", "items", "id", "status"],
    },
    ToolDeclaration {
        name: "state_read",
        arguments: &["entity_id", "entity_ids"],
    },
    ToolDeclaration {
        name: "state_act",
        arguments: &[
            "state_id",
            "action_id",
            "operation",
            "value",
            "key",
            "code",
            "compact",
            "cap",
            "base_observation_id",
        ],
    },
    ToolDeclaration {
        name: "state_eval",
        arguments: &[
            "state_id",
            "expression",
            "world",
            "timeout_ms",
            "observe",
            "compact",
            "cap",
        ],
    },
    ToolDeclaration {
        name: "state_wait",
        arguments: &[
            "text",
            "text_disappears",
            "url",
            "url_match",
            "settle",
            "timeout_ms",
            "compact",
            "cap",
        ],
    },
    ToolDeclaration {
        name: "state_act_batch",
        arguments: &["state_id", "items", "compact", "cap"],
    },
];

/// Browse-compatible tools, enabled by `--browse-compat`.
pub const COMPAT_TOOLS: &[ToolDeclaration] = &[
    ToolDeclaration {
        name: "browse_status",
        arguments: NONE,
    },
    ToolDeclaration {
        name: "browse_navigate",
        arguments: &["url", "tab", "waitUntil"],
    },
    ToolDeclaration {
        name: "browse_snapshot",
        arguments: &["tab", "within", "maxItems"],
    },
    ToolDeclaration {
        name: "browse_click",
        arguments: &["tab", "ref"],
    },
    ToolDeclaration {
        name: "browse_fill",
        arguments: &["tab", "fields"],
    },
    ToolDeclaration {
        name: "browse_select",
        arguments: &["tab", "ref", "values", "value"],
    },
    ToolDeclaration {
        name: "browse_eval",
        arguments: &["tab", "expression"],
    },
    ToolDeclaration {
        name: "browse_tabs",
        arguments: NONE,
    },
];

/// Finds a state-first declaration.
#[must_use]
pub fn state_tool(name: &str) -> Option<&'static ToolDeclaration> {
    STATE_TOOLS.iter().find(|tool| tool.name == name)
}

/// Finds a browse-compatible declaration.
#[must_use]
pub fn compat_tool(name: &str) -> Option<&'static ToolDeclaration> {
    COMPAT_TOOLS.iter().find(|tool| tool.name == name)
}

/// Rejects an argument the declaration does not name.
pub fn validate(arguments: &Value, declaration: &ToolDeclaration) -> Result<(), String> {
    if let Some(fields) = arguments.as_object() {
        for field in fields.keys() {
            if !declaration.arguments.contains(&field.as_str()) {
                return Err(format!("unknown {} argument {field}", declaration.name));
            }
        }
    }
    Ok(())
}
