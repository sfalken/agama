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

#ifdef __cplusplus
}
#endif

#endif
