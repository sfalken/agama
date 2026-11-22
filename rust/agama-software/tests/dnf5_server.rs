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

use agama_software::dnf5_server::{Dnf5Action, Dnf5Server};
use agama_software::state::{Repository, ResolvableSelection, SoftwareState};
use agama_software::{Resolvable, ResolvableType, WriteIssues};
use agama_utils::{api::event::Event, progress};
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

/// Starts the server and sends a Write action with the given state.
async fn write(state: SoftwareState) -> WriteIssues {
    let root = tempfile::tempdir().unwrap();
    let root_dir = Utf8PathBuf::from_path_buf(root.path().join("dnf5")).unwrap();
    let client: UnboundedSender<Dnf5Action> = Dnf5Server::start(&root_dir);

    let (event_tx, _event_rx) = broadcast::channel::<Event>(100);
    let progress = progress::service::Starter::new(event_tx).start();

    let (tx, rx) = oneshot::channel();
    client
        .send(Dnf5Action::Write {
            state,
            progress,
            tx,
        })
        .expect("Failed to send Dnf5Action::Write");
    rx.await.unwrap().expect("The write action failed")
}

#[tokio::test]
async fn test_write() {
    let issues = write(state_with_package(local_repo(), "agama-dnf5-test", false)).await;
    assert!(issues.software.is_empty(), "{:?}", issues.software);
}

#[tokio::test]
async fn test_write_missing_package() {
    let issues = write(state_with_package(local_repo(), "does-not-exist", false)).await;
    assert_eq!(issues.software.len(), 1);
    assert_eq!(issues.software[0].class, "conflict");
}

#[tokio::test]
async fn test_write_unreachable_repository() {
    let repo = fixture_repo("file:///does/not/exist");
    let issues = write(state_with_package(repo, "agama-dnf5-test", false)).await;
    assert_eq!(issues.software.len(), 1);
    assert_eq!(issues.software[0].class, "loadSource");
}
