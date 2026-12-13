use super::{
    ToolServer, Value, required_string, required_u32, required_u64, session_error, to_value,
};
use sha2::{Digest, Sha256};
use state_engine::action::Interaction;
use std::path::Path;

fn upload(name: &str) -> Result<(String, String), String> {
    let root = std::env::var_os("BROWSER_STATE_UPLOAD_DIR")
        .filter(|root| !root.is_empty())
        .ok_or("upload directory not configured")?;
    if Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name) {
        return Err("upload requires a basename".into());
    }
    let root = Path::new(&root)
        .canonicalize()
        .map_err(|_| "invalid upload directory")?;
    let file = root.join(name);
    if file.is_symlink() || !file.is_file() {
        return Err("expected a regular file in the upload directory".into());
    }
    let mut input = std::fs::File::open(&file).map_err(|_| "cannot open upload")?;
    let mut digest = Sha256::new();
    std::io::copy(&mut input, &mut digest).map_err(|_| "cannot hash upload")?;
    Ok((
        file.to_str().ok_or("invalid upload path")?.to_owned(),
        format!("{:x}", digest.finalize()),
    ))
}

impl ToolServer {
    pub(super) fn state_screenshot(&mut self, args: &Value) -> Result<Value, String> {
        required_u64(args, "state_id")?;
        self.session
            .screenshot()
            .map(Value::String)
            .map_err(|e| session_error(&e))
    }

    pub(super) fn state_interact(&mut self, args: &Value) -> Result<Value, String> {
        let state = required_u64(args, "state_id")?;
        let id = required_u32(args, "action_id")?;
        let file = args.get("file").is_some() || args.get("sha256").is_some();
        let destination = args.get("destination_id").is_some();
        let mut digest = None;
        let op = match required_string(args, "operation")?.as_str() {
            "hover" if !file && !destination => Interaction::Hover,
            "drag" if !file => Interaction::Drag(required_u32(args, "destination_id")?),
            "upload" if !destination => {
                let (path, hash) = upload(&required_string(args, "file")?)?;
                if args.get("sha256").is_some_and(|expected| expected != &hash) {
                    return Err("upload digest mismatch".into());
                }
                digest = Some(hash);
                Interaction::Upload(path)
            }
            _ => return Err("invalid arguments for interaction".into()),
        };
        let result = self
            .session
            .interact(state, id, op, digest.as_deref())
            .map_err(|e| session_error(&e))?;
        let mut value = to_value(&result)?;
        if let Some(hash) = digest {
            value["sha256"] = Value::String(hash);
        }
        if let Some(next) = result.next {
            value["next"] = self.render(&next, true, 24)?;
        }
        Ok(value)
    }
}
