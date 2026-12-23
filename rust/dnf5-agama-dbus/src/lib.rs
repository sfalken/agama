//! Install software with libdnf5 through dnf5daemon-server (D-Bus).
//!
//! It is meant to replace the dnf5-agama crate, which links libdnf5 through a
//! C++ shim, with calls to the `org.rpm.dnf.v0` service on the system bus.
//!
//! Usage outline:
//!
//! 1. Write the `.repo` files to `<installroot>/etc/yum.repos.d` (the daemon
//!    has no method to add a repository).
//! 2. Bind-mount `/proc`, `/sys` and `/dev` into the installroot (the daemon
//!    does not do it, and scriptlets fail without them).
//! 3. Open a session with the `installroot` configuration and use the
//!    `Rpm`, `Goal`, `Repo` and `Base` interfaces on its object path.

pub mod proxies;
