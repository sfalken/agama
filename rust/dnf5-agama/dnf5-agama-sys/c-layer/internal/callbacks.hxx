#ifndef DNF5_C_CALLBACKS_HXX_
#define DNF5_C_CALLBACKS_HXX_

#include "callbacks.h"

#include <libdnf5/base/transaction_package.hpp>
#include <libdnf5/repo/download_callbacks.hpp>
#include <libdnf5/rpm/package.hpp>
#include <libdnf5/rpm/transaction_callbacks.hpp>
#include <string>

/// Reports the progress of the downloads.
class DownloadCallbacks : public libdnf5::repo::DownloadCallbacks {
public:
  DownloadCallbacks(Dnf5CommitCallbacks callbacks) : callbacks(callbacks) {}

  // the data of a download is just its description
  void *add_new_download(void *, const char *description, double) override {
    return new std::string(description);
  }

  int progress(void *data, double total, double downloaded) override {
    if (callbacks.download_progress) {
      auto description = static_cast<std::string *>(data);
      callbacks.download_progress(description->c_str(), total, downloaded,
                                  callbacks.user_data);
    }
    return 0;
  }

  int end(void *data, TransferStatus, const char *) override {
    delete static_cast<std::string *>(data);
    return 0;
  }

private:
  Dnf5CommitCallbacks callbacks;
};

/// Reports the installation of the packages.
class InstallCallbacks : public libdnf5::rpm::TransactionCallbacks {
public:
  InstallCallbacks(Dnf5CommitCallbacks callbacks) : callbacks(callbacks) {}

  void install_start(const libdnf5::base::TransactionPackage &item,
                     uint64_t) override {
    if (callbacks.package_start) {
      callbacks.package_start(item.get_package().get_name().c_str(),
                              callbacks.user_data);
    }
  }

  void install_stop(const libdnf5::base::TransactionPackage &item, uint64_t,
                    uint64_t) override {
    if (callbacks.package_stop) {
      callbacks.package_stop(item.get_package().get_name().c_str(),
                             callbacks.user_data);
    }
  }

private:
  Dnf5CommitCallbacks callbacks;
};

#endif
