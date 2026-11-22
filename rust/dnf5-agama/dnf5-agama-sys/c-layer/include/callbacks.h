#ifndef DNF5_C_CALLBACKS_H_
#define DNF5_C_CALLBACKS_H_

#ifdef __cplusplus
extern "C" {
#endif

/// Callbacks to follow the progress of \ref dnf5_commit. Any callback can be
/// NULL. The strings are owned by the caller of the callback and are valid
/// only during the call.
struct Dnf5CommitCallbacks {
  /// Progress of a download.
  /// @param description what is being downloaded (e.g., a package name)
  /// @param total bytes to download
  /// @param downloaded bytes already downloaded
  void (*download_progress)(const char *description, double total,
                            double downloaded, void *user_data);
  /// A package is going to be installed.
  void (*package_start)(const char *name, void *user_data);
  /// A package was installed.
  void (*package_stop)(const char *name, void *user_data);
  /// Passed as is to all the callbacks.
  void *user_data;
};

#ifdef __cplusplus
}
#endif

#endif
