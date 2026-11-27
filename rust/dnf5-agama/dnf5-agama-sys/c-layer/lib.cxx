#include "lib.h"
#include "callbacks.hxx"

#include <cstdlib>
#include <cstring>
#include <exception>
#include <libdnf5/base/base.hpp>
#include <libdnf5/base/goal.hpp>
#include <libdnf5/logger/factory.hpp>
#include <memory>
#include <string>
#include <vector>

struct Dnf5 {
  libdnf5::Base base;
  std::unique_ptr<libdnf5::Goal> goal;
  std::unique_ptr<libdnf5::base::Transaction> transaction;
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
    dnf5->goal = std::make_unique<libdnf5::Goal>(base);
    status_ok(status);
    return dnf5.release();
  } catch (const std::exception &e) {
    status_error(status, e.what());
    return nullptr;
  }
}

void dnf5_free(struct Dnf5 *dnf5) noexcept { delete dnf5; }

void dnf5_log_to_file(struct Dnf5 *dnf5, const char *logdir,
                      const char *filename,
                      struct Dnf5Status *status) noexcept {
  try {
    auto &base = dnf5->base;
    base.get_config().get_logdir_option().set(
        libdnf5::Option::Priority::RUNTIME, logdir);
    base.get_logger()->add_logger(libdnf5::create_file_logger(base, filename));
    status_ok(status);
  } catch (const std::exception &e) {
    status_error(status, e.what());
  }
}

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

void dnf5_select(struct Dnf5 *dnf5, const char *spec, bool skip_if_missing,
                 struct Dnf5Status *status) noexcept {
  try {
    libdnf5::GoalJobSettings settings;
    if (skip_if_missing) {
      settings.set_skip_unavailable(libdnf5::GoalSetting::SET_TRUE);
    }
    dnf5->goal->add_install(spec, settings);
    status_ok(status);
  } catch (const std::exception &e) {
    status_error(status, e.what());
  }
}

void dnf5_resolve(struct Dnf5 *dnf5, bool only_required,
                  struct Dnf5Status *status) noexcept {
  try {
    dnf5->base.get_config().get_install_weak_deps_option().set(
        libdnf5::Option::Priority::RUNTIME, !only_required);
    dnf5->transaction = std::make_unique<libdnf5::base::Transaction>(
        dnf5->goal->resolve());
    if (dnf5->transaction->get_problems() == libdnf5::GoalProblem::NO_PROBLEM) {
      status_ok(status);
      return;
    }

    std::string problems;
    for (const auto &log : dnf5->transaction->get_resolve_logs_as_strings()) {
      problems += log + "\n";
    }
    status_error(status, problems.c_str());
  } catch (const std::exception &e) {
    status_error(status, e.what());
  }
}

unsigned dnf5_packages_to_install(struct Dnf5 *dnf5) noexcept {
  if (!dnf5->transaction) {
    return 0;
  }
  return dnf5->transaction->get_transaction_packages_count();
}

void dnf5_commit(struct Dnf5 *dnf5, const struct Dnf5CommitCallbacks *callbacks,
                 struct Dnf5Status *status) noexcept {
  try {
    if (!dnf5->transaction) {
      status_error(status, "There is no resolved transaction to commit");
      return;
    }

    Dnf5CommitCallbacks no_callbacks = {};
    auto &user_callbacks = callbacks ? *callbacks : no_callbacks;
    dnf5->base.set_download_callbacks(
        std::make_unique<DownloadCallbacks>(user_callbacks));
    dnf5->transaction->set_callbacks(
        std::make_unique<InstallCallbacks>(user_callbacks));

    dnf5->transaction->download();
    auto result = dnf5->transaction->run();
    if (result == libdnf5::base::Transaction::TransactionRunResult::SUCCESS) {
      status_ok(status);
      return;
    }

    std::string message =
        libdnf5::base::Transaction::transaction_result_to_string(result);
    for (const auto &problem : dnf5->transaction->get_transaction_problems()) {
      message += "\n" + problem;
    }
    status_error(status, message.c_str());
  } catch (const std::exception &e) {
    status_error(status, e.what());
  }
}
}
