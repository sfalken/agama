Name:           agama-dnf5-test
Version:        1.0
Release:        1
Summary:        Test package for the dnf5-agama fixtures
License:        GPL-2.0-or-later
BuildArch:      noarch
Requires:       agama-dnf5-test-dep
Recommends:     agama-dnf5-test-extra

%description
Empty package used by the dnf5-agama tests.

%package dep
Summary:        Required by the test package
%description dep
Empty package required by agama-dnf5-test.

%package extra
Summary:        Recommended by the test package
%description extra
Empty package recommended by agama-dnf5-test.

%files
%files dep
%files extra
