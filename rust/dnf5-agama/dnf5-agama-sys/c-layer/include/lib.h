#ifndef DNF5_C_LIB_H_
#define DNF5_C_LIB_H_

#include "callbacks.h"
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef __cplusplus
#define noexcept ;
#endif

enum Dnf5State {
  DNF5_SUCCEED,
  DNF5_FAILED,
};

/// status struct to pass and obtain from calls that can fail.
/// After usage free with \ref dnf5_free_status function.
///
/// Most functions act as *constructors* for this, taking a pointer
/// to it as an output parameter, disregarding the struct current contents
/// and filling it in. Thus, if you reuse a `Dnf5Status` without
/// \ref dnf5_free_status in between, `error` will leak.
struct Dnf5Status {
  enum Dnf5State state;
  /// detailed user error what happens. Only defined when not succeed
  char *error; ///< owned
};

void dnf5_free_status(struct Dnf5Status *s) noexcept;

/// Opaque dnf5 context. It is not thread safe, so it should be used from a
/// single thread.
struct Dnf5;

/// Creates a dnf5 context to install software into the given root.
/// Plugins are disabled.
/// @param root directory of the target system
/// @param[out] status
/// @return dnf5 context or NULL on failure
struct Dnf5 *dnf5_new(const char *root, struct Dnf5Status *status) noexcept;

/// Frees the dnf5 context.
void dnf5_free(struct Dnf5 *dnf5) noexcept;

/// Appends the libdnf5 log messages to a file. Without it, they are not
/// written anywhere.
/// @param dnf5 see \ref dnf5_new
/// @param logdir absolute path of the directory of the log file, in the host
/// system. It is created if it does not exist.
/// @param filename name of the log file
/// @param[out] status (will overwrite existing contents)
void dnf5_log_to_file(struct Dnf5 *dnf5, const char *logdir,
                      const char *filename, struct Dnf5Status *status) noexcept;

/// Adds a repository. It must be called before \ref dnf5_load_repos.
/// @param dnf5 see \ref dnf5_new
/// @param id repository identifier
/// @param baseurl URL of the repository
/// @param gpgkey URL of the key used to check the signatures of the metadata
/// and the packages. If NULL, the signatures are not checked.
/// @param priority repository priority (lower value means higher priority)
/// @param[out] status (will overwrite existing contents)
void dnf5_add_repo(struct Dnf5 *dnf5, const char *id, const char *baseurl,
                   const char *gpgkey, int priority,
                   struct Dnf5Status *status) noexcept;

/// Downloads (if needed) the metadata of the added repositories and loads
/// them, together with the installed packages of the target system.
/// It can be called only once per context.
/// @param dnf5 see \ref dnf5_new
/// @param[out] status (will overwrite existing contents)
void dnf5_load_repos(struct Dnf5 *dnf5, struct Dnf5Status *status) noexcept;

/// Marks a package (or anything that a package spec can match, like a
/// provide) for installation. The request is evaluated by \ref dnf5_resolve.
/// It must be called after \ref dnf5_load_repos.
/// @param dnf5 see \ref dnf5_new
/// @param spec package name or any other package spec
/// @param skip_if_missing if true, \ref dnf5_resolve ignores the request
/// when nothing matches the spec
/// @param[out] status (will overwrite existing contents)
void dnf5_select(struct Dnf5 *dnf5, const char *spec, bool skip_if_missing,
                 struct Dnf5Status *status) noexcept;

/// Runs the dependency solver for the selected packages.
/// @param dnf5 see \ref dnf5_new
/// @param only_required if true, only required packages are installed
/// (ignoring recommended packages)
/// @param[out] status (will overwrite existing contents). It is a failure if
/// the solver finds any problem, and the error contains its description.
void dnf5_resolve(struct Dnf5 *dnf5, bool only_required,
                  struct Dnf5Status *status) noexcept;

/// Amount of packages to install, as found by the last \ref dnf5_resolve.
/// @param dnf5 see \ref dnf5_new
/// @return count of packages
unsigned dnf5_packages_to_install(struct Dnf5 *dnf5) noexcept;

/// Downloads the packages found by \ref dnf5_resolve and installs them into the
/// root of the target system.
/// @param dnf5 see \ref dnf5_new
/// @param callbacks callbacks to follow the progress. It can be NULL.
/// @param[out] status (will overwrite existing contents)
void dnf5_commit(struct Dnf5 *dnf5, const struct Dnf5CommitCallbacks *callbacks,
                 struct Dnf5Status *status) noexcept;

#ifdef __cplusplus
}
#endif

#endif
