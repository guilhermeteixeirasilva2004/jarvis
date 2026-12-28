//! Ferramentas e regras para uma pasta de projeto.

use std::io;
use std::path::Path;

use jarvis_policy_core::{Rules, mentions_secret};
use jarvis_tools_adapters::{FileLimits, FileTools, Snapshots, Workspace};

use crate::config::Config;

/// As ferramentas e a política recebem a mesma pasta, já canônica.
pub fn open(
    root: &Path,
    home: &Path,
    snapshots: &Path,
    config: &Config,
) -> io::Result<(FileTools, Rules)> {
    let files = FileTools {
        workspace: Workspace::open(root, mentions_secret)?,
        snapshots: Snapshots::open(snapshots)?,
        limits: FileLimits {
            max_output_bytes: config.max_tool_output_bytes,
            ..FileLimits::default()
        },
    };
    let rules = Rules {
        workspace: files.workspace.root().to_owned(),
        home: home
            .to_str()
            .ok_or(io::ErrorKind::InvalidFilename)?
            .to_owned(),
        allowed_programs: config.policy.allowed_programs.clone(),
    };
    Ok((files, rules))
}
