/// Callbacks to follow the progress of the installation.
///
/// All the methods are optional. It is the same trait as in the dnf5-agama
/// crate, so the software server can switch backends without changes.
pub trait CommitCallbacks {
    /// Progress of a download.
    ///
    /// * `description`: what is being downloaded (e.g., a package name).
    /// * `total`: bytes to download.
    /// * `downloaded`: bytes already downloaded.
    fn download_progress(&mut self, _description: &str, _total: f64, _downloaded: f64) {}

    /// A package is going to be installed.
    fn package_start(&mut self, _name: &str) {}

    /// A package was installed.
    fn package_stop(&mut self, _name: &str) {}
}
