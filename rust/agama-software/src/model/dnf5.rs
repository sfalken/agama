// Copyright (c) [2026] SUSE LLC
//
// All Rights Reserved.
//
// This program is free software; you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the Free
// Software Foundation; either version 2 of the License, or (at your option)
// any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT
// ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
// FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License for
// more details.
//
// You should have received a copy of the GNU General Public License along
// with this program; if not, contact SUSE LLC.
//
// To contact SUSE LLC about this file by physical or electronic mail, you may
// find current contact information at www.suse.com.

use crate::{
    dnf5_server::{Dnf5Action, Dnf5ServerError},
    model::{state::SoftwareState, ModelAdapter, WriteIssues},
    service,
};
use agama_utils::{
    actor::Handler,
    api::software::{Repository, SoftwareProposal, SystemInfo},
    command::ChrootCommand,
    products::ProductSpec,
    progress,
};
use async_trait::async_trait;
use camino::{Utf8Path, Utf8PathBuf};
use std::collections::HashMap;
use tokio::sync::{mpsc, oneshot};

/// Places of the tool, from txnupd-rootfs, which prepares the root file system
/// for transactional updates.
const ROOTFS_SETUP_PATHS: [&str; 2] = [
    "/usr/sbin/txnupd-rootfs-setup",
    "/usr/bin/txnupd-rootfs-setup",
];

/// [ModelAdapter] implementation for libdnf5 systems.
///
/// It forwards the requests to the [Dnf5Server](crate::dnf5_server::Dnf5Server).
pub struct Dnf5Model {
    sender: mpsc::UnboundedSender<Dnf5Action>,
    progress: Handler<progress::Service>,
    /// Directory of the target system.
    install_dir: Utf8PathBuf,
    /// Whether the product asks to set up the root file system.
    rootfs_setup: bool,
}

impl Dnf5Model {
    pub fn new<P: AsRef<Utf8Path>>(
        sender: mpsc::UnboundedSender<Dnf5Action>,
        progress: Handler<progress::Service>,
        install_dir: P,
    ) -> Self {
        Self {
            sender,
            progress,
            install_dir: install_dir.as_ref().to_path_buf(),
            rootfs_setup: false,
        }
    }

    fn send(&self, action: Dnf5Action) -> Result<(), service::Error> {
        self.sender
            .send(action)
            .map_err(|_| Dnf5ServerError::ActionSendFailed)?;
        Ok(())
    }
}

#[async_trait]
impl ModelAdapter for Dnf5Model {
    fn set_product(&mut self, product_spec: ProductSpec) {
        self.rootfs_setup = product_spec.software.txnupd_rootfs_setup;
    }

    // The offline media and the Driver Update Disks are not supported yet.
    fn predefined_repositories(&self) -> Vec<Repository> {
        vec![]
    }

    // The locale is not used yet.
    async fn write(
        &mut self,
        software: SoftwareState,
        _l10n: Handler<agama_l10n::Service>,
        progress: Handler<progress::Service>,
    ) -> Result<WriteIssues, service::Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Dnf5Action::Write {
            state: Box::new(software),
            progress,
            tx,
        })?;
        Ok(rx.await??)
    }

    // The patterns and the registration are not supported yet.
    async fn system_info(&self) -> Result<SystemInfo, service::Error> {
        Ok(SystemInfo::default())
    }

    // The used space is not calculated yet.
    async fn proposal(&self) -> Result<SoftwareProposal, service::Error> {
        Ok(SoftwareProposal {
            used_space: 0,
            patterns: HashMap::new(),
        })
    }

    async fn refresh(&mut self) -> Result<(), service::Error> {
        unimplemented!()
    }

    async fn finish(&self) -> Result<(), service::Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Dnf5Action::Finish(tx))?;
        Ok(rx.await??)
    }

    // It does not use the server, which stops on finish.
    async fn setup_target(&self) -> Result<(), service::Error> {
        if !self.rootfs_setup {
            return Ok(());
        }
        let Some(tool) = find_rootfs_setup(&self.install_dir) else {
            return Err(service::Error::MissingRootfsSetup);
        };

        // the tool can only set up GRUB when it runs within the target
        let mut command = ChrootCommand::new(&self.install_dir)?.cmd(tool);
        let output = command.output().await?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        tracing::info!("{tool} output: {}", stdout.trim());
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !stderr.is_empty() {
            tracing::warn!("{tool} errors: {stderr}");
        }
        if !output.status.success() {
            return Err(service::Error::RootfsSetup {
                status: output.status,
                stderr,
            });
        }
        Ok(())
    }

    async fn install(&self) -> Result<bool, service::Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Dnf5Action::Install {
            progress: self.progress.clone(),
            tx,
        })?;
        Ok(rx.await??)
    }
}

/// Returns the path of the tool within the given root, if it is installed.
fn find_rootfs_setup(root: &Utf8Path) -> Option<&'static str> {
    ROOTFS_SETUP_PATHS
        .into_iter()
        .find(|path| root.join(path.trim_start_matches('/')).exists())
}

#[cfg(test)]
mod tests {
    use super::find_rootfs_setup;
    use camino::Utf8Path;

    #[test]
    fn test_find_rootfs_setup() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        assert_eq!(find_rootfs_setup(root), None);

        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::write(root.join("usr/bin/txnupd-rootfs-setup"), "").unwrap();
        assert_eq!(
            find_rootfs_setup(root),
            Some("/usr/bin/txnupd-rootfs-setup")
        );
    }
}
