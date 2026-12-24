use std::path::{Path, PathBuf};

pub const DEFAULT: &str = "main";

/// Accepts an agent name that is a single path component.
pub fn parse_name(name: &str) -> Result<String, String> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err("an agent name is one directory name, without path separators".to_string());
    }
    Ok(name.to_string())
}

pub fn sessions_path(home: &Path, agent: &str) -> PathBuf {
    home.join(".openclaw")
        .join("agents")
        .join(agent)
        .join("sessions")
        .join("sessions.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_single_path_components() {
        for name in ["main", "codex-usage", "日本", "..."] {
            assert_eq!(parse_name(name).as_deref(), Ok(name));
        }
        for name in ["", ".", "..", "a/b", "/a", "../main", "a\\b", "a\0"] {
            assert!(parse_name(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn joins_the_agent_below_home() {
        assert_eq!(
            sessions_path(Path::new("/home/u"), "work"),
            Path::new("/home/u/.openclaw/agents/work/sessions/sessions.json")
        );
    }
}
