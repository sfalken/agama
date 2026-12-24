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

use agama_software::dnf5_server::Dnf5Server;
use agama_software::state::{Repository, ResolvableSelection, SoftwareState};
use agama_software::{service, Dnf5Model, ModelAdapter, Resolvable, ResolvableType};
use agama_utils::{
    actor::Handler,
    api::event::Event,
    issue,
    products::{ProductSpec, ProductTemplate},
    progress,
};
use camino::Utf8PathBuf;
use tokio::sync::broadcast;

/// Returns a product which does not ask to set up the root file system.
fn product() -> ProductSpec {
    let path = Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../test/share/products.d/tumbleweed.yaml");
    ProductTemplate::load_from(path)
        .unwrap()
        .to_product_spec(None)
        .unwrap()
}

struct TestModel {
    // keeps the directories alive
    _dir: tempfile::TempDir,
    install_dir: Utf8PathBuf,
    model: Dnf5Model,
    l10n: Handler<agama_l10n::Service>,
    progress: Handler<progress::Service>,
}

impl TestModel {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = Utf8PathBuf::from_path_buf(dir.path().to_path_buf()).unwrap();
        let install_dir = base.join("mnt");
        std::fs::create_dir(&install_dir).unwrap();
        let sender = Dnf5Server::start(&base.join("dnf5"), &install_dir, &base.join("log"));

        let (events, _event_rx) = broadcast::channel::<Event>(100);
        let progress = progress::service::Starter::new(events.clone()).start();
        let issues = issue::Service::starter(events.clone()).start();
        let l10n = agama_l10n::test_utils::start_service(events, issues).await;
        Self {
            model: Dnf5Model::new(sender, progress.clone(), &install_dir),
            install_dir,
            _dir: dir,
            l10n,
            progress,
        }
    }

    fn state() -> SoftwareState {
        let path =
            Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dnf5-agama/fixtures/repo");
        let mut state = SoftwareState::new("test_product");
        state.repositories = vec![Repository {
            name: "fixture".to_string(),
            alias: "fixture".to_string(),
            url: format!("file://{path}"),
            enabled: true,
            priority: None,
            autorefresh: false,
        }];
        state.resolvables.add_or_replace_resolvable(
            &Resolvable::new("agama-dnf5-test", ResolvableType::Package),
            ResolvableSelection::Selected,
        );
        state
    }

    /// Adds a fake txnupd-rootfs-setup to the target.
    fn add_rootfs_setup(&self, script: &str) {
        let bin_dir = self.install_dir.join("usr/bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::write(bin_dir.join("txnupd-rootfs-setup"), script).unwrap();
    }

    async fn write(&mut self) {
        let issues = self
            .model
            .write(Self::state(), self.l10n.clone(), self.progress.clone())
            .await
            .unwrap();
        assert!(issues.is_empty(), "{:?}", issues.software);
    }
}

#[tokio::test]
#[cfg_attr(feature = "dnf5-dbus", ignore = "needs dnf5daemon-server and root")]
async fn test_write_and_finish() {
    let mut model = TestModel::start().await;
    model.write().await;

    let proposal = model.model.proposal().await.unwrap();
    assert_eq!(proposal.used_space, 0);
    assert!(model.model.system_info().await.unwrap().patterns.is_empty());
    assert!(model.model.finish().await.is_ok());
    // the server is stopped after finishing
    assert!(model.model.finish().await.is_err());
}

#[tokio::test]
async fn test_setup_target() {
    let mut model = TestModel::start().await;
    let mut product = product();
    product.software.txnupd_rootfs_setup = true;
    model.model.set_product(product);
    // the product requires the tool
    assert!(matches!(
        model.model.setup_target().await,
        Err(service::Error::MissingRootfsSetup)
    ));

    // the real chroot needs root privileges, so use the fake one
    let bin_dir = Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../share/bin");
    let path = std::env::var("PATH").unwrap();
    std::env::set_var("PATH", format!("{bin_dir}:{path}"));

    model.add_rootfs_setup("exit 0");
    assert!(model.model.setup_target().await.is_ok());

    model.add_rootfs_setup("exit 1");
    assert!(matches!(
        model.model.setup_target().await,
        Err(service::Error::RootfsSetup { .. })
    ));
}

#[tokio::test]
async fn test_setup_target_not_requested() {
    let mut model = TestModel::start().await;
    model.model.set_product(product());
    // the tool is not run, even if the target includes it
    model.add_rootfs_setup("exit 1");
    assert!(model.model.setup_target().await.is_ok());
}

// rpm changes the root directory, which needs root privileges. Run it with:
// unshare -r cargo test -p agama-software --test dnf5_model -- --ignored
#[tokio::test]
#[ignore = "needs root"]
async fn test_install() {
    let mut model = TestModel::start().await;
    model.write().await;
    assert!(model.model.install().await.unwrap());
    assert!(model.model.finish().await.is_ok());
}
