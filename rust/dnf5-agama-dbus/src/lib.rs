//! Install software with libdnf5 through dnf5daemon-server (D-Bus).
//!
//! It is meant to replace the dnf5-agama crate, which links libdnf5 through a
//! C++ shim, with calls to the `org.rpm.dnf.v0` service on the system bus.
//! [Dnf5] offers the same API as the dnf5-agama context.
//!
//! Notes:
//!
//! * The daemon has no method to add a repository, so [Dnf5::add_repo] writes
//!   a `.repo` file to a private directory of the host, which the session
//!   gets as `reposdir`. Nothing is left in the target system, and the
//!   directory is removed when the context is dropped.
//! * The daemon does not mount `/proc`, `/sys` and `/dev` in the installroot,
//!   and some scriptlets fail without them: the caller must mount them before
//!   [Dnf5::commit].
//! * The session interfaces (`Rpm`, `Goal`, `Repo` and `Base`) live on the
//!   object path of the session opened with the `installroot` configuration.

pub mod callbacks;
pub use callbacks::CommitCallbacks;
mod dnf5;
pub use dnf5::Dnf5;
pub mod errors;
pub use errors::{Dnf5Error, Problem, ProblemKind};
pub mod proxies;
