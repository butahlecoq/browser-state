use serde_json::Value;

pub(crate) struct ToolDeclaration<H> {
    definition: Value,
    handler: H,
}

impl<H: Copy> ToolDeclaration<H> {
    pub(crate) fn new(definition: Value, handler: H) -> Self {
        Self {
            definition,
            handler,
        }
    }

    pub(crate) fn definition(&self) -> Value {
        self.definition.clone()
    }

    pub(crate) fn named(&self, name: &str) -> bool {
        self.definition["name"] == name
    }

    pub(crate) fn handler(&self, arguments: &Value) -> Result<H, String> {
        let name = self.definition["name"].as_str().expect("tool name");
        let fields = arguments
            .as_object()
            .ok_or_else(|| format!("{name} arguments must be an object"))?;
        let properties = &self.definition["inputSchema"]["properties"];
        for (field, value) in fields {
            let Some(property) = properties.get(field) else {
                return Err(format!("unknown {name} argument {field}"));
            };
            if let Some(choices) = property["enum"].as_array()
                && !choices.contains(value)
            {
                return Err(format!(
                    "{name} argument {field} must be one of {}",
                    property["enum"]
                ));
            }
        }
        Ok(self.handler)
    }
}
