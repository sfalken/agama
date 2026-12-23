//! D-Bus proxies for the dnf5daemon-server interfaces used by Agama.
//!
//! Written by hand from the introspection XML files of dnf5
//! (dnf5daemon-server/dbus/interfaces/org.rpm.dnf.v0.*.xml). Only the members
//! the installer needs are declared.
//!
//! The daemon uses snake_case member names, so every member sets its name
//! explicitly (zbus would convert it to PascalCase otherwise).
//!
//! The session interfaces (`Base`, `Goal`, `Repo` and `Rpm`) live on the
//! object path returned by [SessionManagerProxy::open_session], which must be
//! set when building their proxies.

use std::collections::HashMap;

use zbus::{
    proxy,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

/// Options argument (`a{sv}`) of the daemon methods.
pub type Options<'a> = HashMap<&'a str, &'a Value<'a>>;

/// Dictionary (`a{sv}`) returned by the daemon.
pub type Dict = HashMap<String, OwnedValue>;

/// Item of a resolved transaction (`(sssa{sv}a{sv})`): object type, action,
/// reason, attributes and the object (e.g., the package) itself.
pub type TransactionItem = (String, String, String, Dict, Dict);

#[proxy(
    interface = "org.rpm.dnf.v0.SessionManager",
    default_service = "org.rpm.dnf.v0",
    default_path = "/org/rpm/dnf/v0"
)]
pub trait SessionManager {
    /// Opens a session. Options include `config` (a{sv}, e.g. `installroot`)
    /// and `load_system_repo` / `load_available_repos`.
    #[zbus(name = "open_session")]
    fn open_session(&self, options: Options<'_>) -> zbus::Result<OwnedObjectPath>;

    #[zbus(name = "close_session")]
    fn close_session(&self, session_object_path: &ObjectPath<'_>) -> zbus::Result<bool>;
}

#[proxy(interface = "org.rpm.dnf.v0.Base", default_service = "org.rpm.dnf.v0")]
pub trait Base {
    #[zbus(name = "read_all_repos")]
    fn read_all_repos(&self) -> zbus::Result<bool>;

    /// Returns the success flag and an error message.
    #[zbus(name = "clean")]
    fn clean(&self, cache_type: &str) -> zbus::Result<(bool, String)>;

    #[zbus(signal, name = "download_add_new")]
    fn download_add_new(
        &self,
        session_object_path: ObjectPath<'_>,
        download_id: &str,
        description: &str,
        total_to_download: i64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "download_progress")]
    fn download_progress(
        &self,
        session_object_path: ObjectPath<'_>,
        download_id: &str,
        total_to_download: i64,
        downloaded: i64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "download_end")]
    fn download_end(
        &self,
        session_object_path: ObjectPath<'_>,
        download_id: &str,
        transfer_status: u32,
        message: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "repo_key_import_request")]
    fn repo_key_import_request(
        &self,
        session_object_path: ObjectPath<'_>,
        key_id: &str,
        user_ids: Vec<String>,
        key_fingerprint: &str,
        key_url: &str,
        timestamp: i64,
    ) -> zbus::Result<()>;
}

#[proxy(interface = "org.rpm.dnf.v0.Goal", default_service = "org.rpm.dnf.v0")]
pub trait Goal {
    /// Resolves the goal. Returns the transaction items and the result
    /// (0 = no problem, 1 = no problem but there are warnings, 2 = error).
    #[zbus(name = "resolve")]
    fn resolve(&self, options: Options<'_>) -> zbus::Result<(Vec<TransactionItem>, u32)>;

    #[zbus(name = "get_transaction_problems_string")]
    fn get_transaction_problems_string(&self) -> zbus::Result<Vec<String>>;

    #[zbus(name = "get_transaction_problems")]
    fn get_transaction_problems(&self) -> zbus::Result<Vec<Dict>>;

    /// Downloads and runs the resolved transaction. It blocks until the
    /// transaction ends; follow the progress with the `Base` and `Rpm` signals.
    #[zbus(name = "do_transaction")]
    fn do_transaction(&self, options: Options<'_>) -> zbus::Result<()>;

    /// Returns the success flag and an error message.
    #[zbus(name = "cancel")]
    fn cancel(&self) -> zbus::Result<(bool, String)>;

    #[zbus(name = "reset")]
    fn reset(&self) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.rpm.dnf.v0.rpm.Repo",
    default_service = "org.rpm.dnf.v0"
)]
pub trait Repo {
    #[zbus(name = "list")]
    fn list(&self, options: Options<'_>) -> zbus::Result<Vec<Dict>>;

    /// Answers a `repo_key_import_request` signal.
    #[zbus(name = "confirm_key")]
    fn confirm_key(&self, key_id: &str, confirmed: bool) -> zbus::Result<()>;

    #[zbus(name = "enable")]
    fn enable(&self, repo_ids: &[&str]) -> zbus::Result<()>;

    #[zbus(name = "disable")]
    fn disable(&self, repo_ids: &[&str]) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.rpm.dnf.v0.rpm.Rpm",
    default_service = "org.rpm.dnf.v0"
)]
pub trait Rpm {
    /// Adds the specs to the goal. Specs are matched against names, provides
    /// (e.g. `pattern() = kalpa_base`), file names and binaries.
    #[zbus(name = "install")]
    fn install(&self, pkg_specs: &[&str], options: Options<'_>) -> zbus::Result<()>;

    #[zbus(name = "remove")]
    fn remove(&self, pkg_specs: &[&str], options: Options<'_>) -> zbus::Result<()>;

    #[zbus(name = "list")]
    fn list(&self, options: Options<'_>) -> zbus::Result<Vec<Dict>>;

    #[zbus(signal, name = "transaction_before_begin")]
    fn transaction_before_begin(
        &self,
        session_object_path: ObjectPath<'_>,
        total: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_action_start")]
    fn transaction_action_start(
        &self,
        session_object_path: ObjectPath<'_>,
        nevra: &str,
        action: u32,
        total: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_action_stop")]
    fn transaction_action_stop(
        &self,
        session_object_path: ObjectPath<'_>,
        nevra: &str,
        total: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_script_error")]
    fn transaction_script_error(
        &self,
        session_object_path: ObjectPath<'_>,
        nevra: &str,
        scriptlet_type: u32,
        return_code: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_unpack_error")]
    fn transaction_unpack_error(
        &self,
        session_object_path: ObjectPath<'_>,
        nevra: &str,
    ) -> zbus::Result<()>;

    /// Final result of the transaction: false if any element failed (e.g., a
    /// `%pre` scriptlet, which makes rpm skip the package).
    #[zbus(signal, name = "transaction_after_complete")]
    fn transaction_after_complete(
        &self,
        session_object_path: ObjectPath<'_>,
        success: bool,
    ) -> zbus::Result<()>;
}
