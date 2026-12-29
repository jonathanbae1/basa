//! The workspace settings every device shares (`Basa Workspace/`, `basa_vault::workspace`).
use basa_vault::workspace::{self, COLOR, ICON, records};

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

/// One folder's overview layout; `error` is set when its record cannot be read, and the caller must not overwrite it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiFolderLayout {
    pub folder_id: String,
    pub sections: Vec<String>,
    pub error: Option<String>,
}

/// One shared connection of a folder. Only a web link carries a URL.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiFolderConnection {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub url: Option<String>,
}

impl From<records::FolderConnection> for FfiFolderConnection {
    fn from(connection: records::FolderConnection) -> Self {
        Self {
            id: connection.id,
            kind: connection.kind,
            name: connection.name,
            url: connection.url,
        }
    }
}

impl From<FfiFolderConnection> for records::FolderConnection {
    fn from(connection: FfiFolderConnection) -> Self {
        Self {
            id: connection.id,
            kind: connection.kind,
            name: connection.name,
            url: connection.url,
        }
    }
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

    /// The layout of each folder in `folder_ids`. A missing record is the default layout; a record that cannot be
    /// read carries an error and empty sections.
    pub fn folder_layouts(
        &self,
        folder_ids: Vec<String>,
    ) -> Result<Vec<FfiFolderLayout>, VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        Ok(records::folder_layouts(&root, &folder_ids)
            .into_iter()
            .map(|layout| FfiFolderLayout {
                folder_id: layout.folder_id,
                sections: layout.sections,
                error: layout.error,
            })
            .collect())
    }

    /// Replaces the layout in `before`, as it was read, with `after`. A record another device changed is refused.
    pub fn save_folder_layout(
        &self,
        folder_id: String,
        before: Vec<String>,
        after: Vec<String>,
    ) -> Result<(), VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        records::save_folder_layout(&root, &folder_id, &before, &after).map_err(refused)
    }

    /// The shared connections of one folder, by name then id. A record that cannot be read is an error.
    pub fn folder_connections(
        &self,
        folder_id: String,
    ) -> Result<Vec<FfiFolderConnection>, VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        let connections =
            records::folder_connections(&root, &folder_id).map_err(|error| VaultError::Io {
                path: workspace::DIR.into(),
                message: error.to_string(),
            })?;
        Ok(connections
            .into_iter()
            .map(FfiFolderConnection::from)
            .collect())
    }

    /// Adds one shared connection. A duplicate, a private link, a local path or a record that cannot be read is refused.
    pub fn add_folder_connection(
        &self,
        folder_id: String,
        connection: FfiFolderConnection,
    ) -> Result<(), VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        let connection = connection.into();
        records::add_folder_connection(&root, &folder_id, &connection).map_err(refused)
    }

    /// Removes the connection in `before`, as it was read. A record another device changed is refused.
    pub fn remove_folder_connection(
        &self,
        folder_id: String,
        before: FfiFolderConnection,
    ) -> Result<(), VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        let before = before.into();
        records::remove_folder_connection(&root, &folder_id, &before).map_err(refused)
    }
}
