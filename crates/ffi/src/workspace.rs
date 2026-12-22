//! The workspace settings every device shares (`Basa Workspace/`, `basa_vault::workspace`).
use basa_vault::workspace::{self, COLOR, ICON};

use crate::{VaultError, VaultHandle, lock};

/// The shared settings as they are stored; `None` where nothing was chosen yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct FfiWorkspaceSettings {
    pub name: Option<String>,
    /// One emoji; an empty text is the default icon, chosen on purpose.
    pub icon: Option<String>,
    /// The name of an accent color, or `automatic`.
    pub color: Option<String>,
    /// The ids of the Home sections in their order, a hidden one with `-` before it. Empty: the default layout.
    pub home: Vec<String>,
}

fn refused(error: std::io::Error) -> VaultError {
    VaultError::WriteRefused {
        message: error.to_string(),
    }
}

#[uniffi::export]
impl VaultHandle {
    /// The shared settings. A record this version cannot read is an error.
    pub fn workspace_settings(&self) -> Result<FfiWorkspaceSettings, VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        let read = || {
            Ok(FfiWorkspaceSettings {
                name: workspace::label(&root)?,
                icon: workspace::choice(&root, ICON)?,
                color: workspace::choice(&root, COLOR)?,
                home: workspace::home(&root)?,
            })
        };
        read().map_err(|error: std::io::Error| VaultError::Io {
            path: workspace::DIR.into(),
            message: error.to_string(),
        })
    }

    /// Writes each setting that differs between `before`, as it was read, and `after`. A setting another device changed
    /// since is refused (`WriteRefused`). A setting that `after` leaves out is not removed.
    pub fn save_workspace_settings(
        &self,
        before: FfiWorkspaceSettings,
        after: FfiWorkspaceSettings,
    ) -> Result<(), VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        if let Some(name) = after.name.filter(|name| before.name.as_ref() != Some(name)) {
            workspace::rename(&root, before.name.as_deref(), &name).map_err(refused)?;
        }
        for (path, old, new) in [
            (ICON, &before.icon, &after.icon),
            (COLOR, &before.color, &after.color),
        ] {
            if let Some(value) = new {
                workspace::save_choice(&root, path, old.as_deref(), value).map_err(refused)?;
            }
        }
        if before.home != after.home {
            workspace::save_home(&root, &before.home, &after.home).map_err(refused)?;
        }
        Ok(())
    }
}
