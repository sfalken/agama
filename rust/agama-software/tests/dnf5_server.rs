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

use agama_software::dnf5_server::{Dnf5Action, Dnf5Server, Dnf5ServerError, Dnf5ServerResult};
use agama_software::state::{Repository, ResolvableSelection, SoftwareState};
use agama_software::{Resolvable, ResolvableType, WriteIssues};
use agama_utils::{actor::Handler, api::event::Event, progress};
use camino::Utf8PathBuf;
use tokio::sync::{broadcast, mpsc::UnboundedSender, oneshot};

fn fixture_repo(url: &str) -> Repository {
    Repository {
        name: "fixture".to_string(),
        alias: "fixture".to_string(),
        url: url.to_string(),
        enabled: true,
        priority: None,
        autorefresh: false,
    }
}

fn local_repo() -> Repository {
    let path = Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dnf5-agama/fixtures/repo");
    fixture_repo(&format!("file://{path}"))
}

fn state_with_package(repo: Repository, package: &str, only_required: bool) -> SoftwareState {
    let mut state = SoftwareState::new("test_product");
    state.repositories = vec![repo];
    state.resolvables.add_or_replace_resolvable(
        &Resolvable::new(package, ResolvableType::Package),
        ResolvableSelection::Selected,
    );
    state.options.only_required = only_required;
    state
}

/// Test harness: a server using temporary directories.
struct TestServer {
    // keeps the directories alive
    _dir: tempfile::TempDir,
    install_dir: Utf8PathBuf,
    client: UnboundedSender<Dnf5Action>,
    progress: Handler<progress::Service>,
}

impl TestServer {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = Utf8PathBuf::from_path_buf(dir.path().to_path_buf()).unwrap();
        let install_dir = base.join("mnt");
        std::fs::create_dir(&install_dir).unwrap();
        let client = Dnf5Server::start(&base.join("dnf5"), &install_dir, &base.join("log"));

        let (event_tx, _event_rx) = broadcast::channel::<Event>(100);
        let progress = progress::service::Starter::new(event_tx).start();
        Self {
            _dir: dir,
            install_dir,
            client,
            progress,
        }
    }

    async fn write(&self, state: SoftwareState) -> WriteIssues {
        let (tx, rx) = oneshot::channel();
        self.client
            .send(Dnf5Action::Write {
                state: Box::new(state),
                progress: self.progress.clone(),
                tx,
            })
            .expect("Failed to send Dnf5Action::Write");
        rx.await.unwrap().expect("The write action failed")
    }

    async fn install(&self) -> Dnf5ServerResult<bool> {
        let (tx, rx) = oneshot::channel();
        self.client
            .send(Dnf5Action::Install {
                progress: self.progress.clone(),
                tx,
            })
            .expect("Failed to send Dnf5Action::Install");
        rx.await.unwrap()
    }
}

#[tokio::test]
#[cfg_attr(feature = "dnf5-dbus", ignore = "needs dnf5daemon-server and root")]
async fn test_write() {
    let server = TestServer::start();
    let issues = server
        .write(state_with_package(local_repo(), "agama-dnf5-test", false))
        .await;
    assert!(issues.software.is_empty(), "{:?}", issues.software);
}

#[tokio::test]
#[cfg_attr(feature = "dnf5-dbus", ignore = "needs dnf5daemon-server and root")]
async fn test_write_missing_package() {
    let server = TestServer::start();
    let issues = server
        .write(state_with_package(local_repo(), "does-not-exist", false))
        .await;
    assert_eq!(issues.software.len(), 1);
    assert_eq!(issues.software[0].class, "conflict");
}

#[tokio::test]
#[cfg_attr(feature = "dnf5-dbus", ignore = "needs dnf5daemon-server and root")]
async fn test_write_unreachable_repository() {
    let server = TestServer::start();
    let repo = fixture_repo("file:///does/not/exist");
    let issues = server
        .write(state_with_package(repo, "agama-dnf5-test", false))
        .await;
    assert_eq!(issues.software.len(), 1);
    assert_eq!(issues.software[0].class, "loadSource");
}

#[tokio::test]
async fn test_install_without_write() {
    let server = TestServer::start();
    assert!(matches!(
        server.install().await,
        Err(Dnf5ServerError::MissingState)
    ));
}

// rpm changes the root directory, which needs root privileges. Run it with:
// unshare -r cargo test -p agama-software --test dnf5_server -- --ignored
#[tokio::test]
#[ignore = "needs root"]
async fn test_install() {
    let server = TestServer::start();
    let issues = server
        .write(state_with_package(local_repo(), "agama-dnf5-test", true))
        .await;
    assert!(issues.software.is_empty(), "{:?}", issues.software);

    assert!(server.install().await.unwrap());
    assert!(server.install_dir.join("usr/lib/sysimage/rpm").exists());
}
