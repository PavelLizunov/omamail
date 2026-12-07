//! Pi integration. Every conversation owns a private Pi directory so session
//! files, skills, project instructions and MCP servers of the owner's
//! interactive workspace never become authority to act on mail. Model
//! configuration and credentials stay the owner's.
use std::path::{Path, PathBuf};

/// Linking shares the owner's model catalog and credentials without copying
/// secrets into mail storage. Settings, extensions and skills stay out.
const SHARED: [&str; 2] = ["models.json", "auth.json"];

/// The owner's Pi configuration directory, overridable exactly as Pi itself.
pub(super) fn owner_root() -> Result<PathBuf, &'static str> {
    if let Some(path) = std::env::var_os("PI_CODING_AGENT_DIR").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME").ok_or("agent_config_unavailable")?;
    Ok(PathBuf::from(home).join(".pi/agent"))
}

fn replace_symlink(target: &Path, source: &Path) -> Result<(), &'static str> {
    match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if std::fs::read_link(target).ok().as_deref() == Some(source) {
                return Ok(());
            }
            std::fs::remove_file(target).map_err(|_| "agent_storage_unavailable")?;
        }
        Ok(_) => return Err("agent_unsafe_storage"),
        Err(_) => {}
    }
    std::os::unix::fs::symlink(source, target).map_err(|_| "agent_storage_unavailable")
}

/// Pi owns its state inside the conversation's own turn directory, beside the
/// job records, so the store's root keeps holding turn IDs only.
const STATE: &str = "pi-state";

/// The conversation's working directory, private configuration and session
/// directory. Pi groups resumable sessions by working directory, so all turns of
/// one conversation share these. Building argv must not touch the disk, so only
/// `prepare` creates and links them.
pub(super) fn paths(
    path: &Path,
    conversation: &str,
) -> Result<(PathBuf, PathBuf, PathBuf), &'static str> {
    super::storage::check_id(conversation)?;
    if !path.is_absolute() {
        return Err("agent_storage_unavailable");
    }
    let base = path.join(conversation).join(STATE);
    Ok((base.join("agent"), base.join("sessions"), base))
}

pub(super) fn prepare(
    path: &Path,
    conversation: &str,
    owner: &Path,
) -> Result<(PathBuf, PathBuf), &'static str> {
    let (agent, sessions, base) = paths(path, conversation)?;
    for directory in [&base, &agent, &sessions] {
        std::fs::create_dir_all(directory).map_err(|_| "agent_storage_unavailable")?;
    }
    for name in SHARED {
        let source = owner.join(name);
        if source.is_file() {
            replace_symlink(&agent.join(name), &source)?;
        }
    }
    Ok((base, agent))
}

/// The launch binds ownership: the tool server learns the job from its own
/// argv, never from model-supplied arguments, and exposes one content-only tool.
/// Only this server is configured, so the owner's own servers do not connect.
pub(super) fn write_tools(
    agent: &Path,
    exe: &Path,
    id: &str,
    proposals: bool,
) -> Result<(), &'static str> {
    let servers = if proposals {
        serde_json::json!({"mcpServers":{"omamail":{
            "command": exe, "args": ["agent-mcp", id],
            "exposure": "direct",
            "description": "Record a draft proposal for the owner to review."
        }}})
    } else {
        serde_json::json!({"mcpServers":{}})
    };
    std::fs::write(
        agent.join("mcp.json"),
        serde_json::to_vec(&servers).map_err(|_| "agent_storage_unavailable")?,
    )
    .map_err(|_| "agent_storage_unavailable")
}
