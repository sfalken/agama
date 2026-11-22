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
    products::ProductSpec,
    progress,
};
use async_trait::async_trait;
use std::collections::HashMap;
use tokio::sync::{mpsc, oneshot};

/// [ModelAdapter] implementation for libdnf5 systems.
///
/// It forwards the requests to the [Dnf5Server](crate::dnf5_server::Dnf5Server).
pub struct Dnf5Model {
    sender: mpsc::UnboundedSender<Dnf5Action>,
    progress: Handler<progress::Service>,
}

impl Dnf5Model {
    pub fn new(
        sender: mpsc::UnboundedSender<Dnf5Action>,
        progress: Handler<progress::Service>,
    ) -> Self {
        Self { sender, progress }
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
    fn set_product(&mut self, _product_spec: ProductSpec) {}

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

    async fn install(&self) -> Result<bool, service::Error> {
        let (tx, rx) = oneshot::channel();
        self.send(Dnf5Action::Install {
            progress: self.progress.clone(),
            tx,
        })?;
        Ok(rx.await??)
    }
}
