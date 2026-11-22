#include "lib.h"

#include <cstdlib>
#include <cstring>
#include <exception>
#include <libdnf5/base/base.hpp>
#include <memory>
#include <string>
#include <vector>

struct Dnf5 {
  libdnf5::Base base;
};

static void status_ok(struct Dnf5Status *status) {
  status->state = DNF5_SUCCEED;
  status->error = nullptr;
}

static void status_error(struct Dnf5Status *status, const char *message) {
  status->state = DNF5_FAILED;
  status->error = strdup(message);
}

extern "C" {

void dnf5_free_status(struct Dnf5Status *s) noexcept {
  free(s->error);
  s->error = nullptr;
}

struct Dnf5 *dnf5_new(const char *root, struct Dnf5Status *status) noexcept {
  try {
    auto dnf5 = std::make_unique<Dnf5>();
    auto &base = dnf5->base;
    base.load_config();
    base.get_config().get_installroot_option().set(
        libdnf5::Option::Priority::RUNTIME, root);
    // plugins (e.g., the transactional-update one) must not run during the
    // installation
    base.enable_disable_plugins({"*"}, false);
    base.setup();
    status_ok(status);
    return dnf5.release();
  } catch (const std::exception &e) {
    status_error(status, e.what());
    return nullptr;
  }
}

void dnf5_free(struct Dnf5 *dnf5) noexcept { delete dnf5; }

void dnf5_add_repo(struct Dnf5 *dnf5, const char *id, const char *baseurl,
                   const char *gpgkey, int priority,
                   struct Dnf5Status *status) noexcept {
  try {
    auto repo = dnf5->base.get_repo_sack()->create_repo(id);
    auto &config = repo->get_config();
    config.get_baseurl_option().set(libdnf5::Option::Priority::RUNTIME,
                                    std::vector<std::string>{baseurl});
    config.get_priority_option().set(libdnf5::Option::Priority::RUNTIME,
                                     priority);
    // a repository that cannot be loaded must be reported, not skipped
    config.get_skip_if_unavailable_option().set(
        libdnf5::Option::Priority::RUNTIME, false);
    // like gpgcheck=1/0 in a zypp repo: check both the metadata and the
    // packages, but only if there is a key
    bool check = gpgkey != nullptr;
    if (check) {
      config.get_gpgkey_option().set(libdnf5::Option::Priority::RUNTIME,
                                     std::vector<std::string>{gpgkey});
    }
    config.get_repo_gpgcheck_option().set(libdnf5::Option::Priority::RUNTIME,
                                          check);
    config.get_pkg_gpgcheck_option().set(libdnf5::Option::Priority::RUNTIME,
                                         check);
    status_ok(status);
  } catch (const std::exception &e) {
    status_error(status, e.what());
  }
}

void dnf5_load_repos(struct Dnf5 *dnf5, struct Dnf5Status *status) noexcept {
  try {
    dnf5->base.get_repo_sack()->load_repos();
    status_ok(status);
  } catch (const std::exception &e) {
    status_error(status, e.what());
  }
}
}
