#include "lib.h"

#include <cstdlib>
#include <cstring>
#include <exception>
#include <libdnf5/base/base.hpp>
#include <memory>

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
}
