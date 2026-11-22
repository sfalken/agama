#ifndef DNF5_C_LIB_H_
#define DNF5_C_LIB_H_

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

#ifdef __cplusplus
}
#endif

#endif
