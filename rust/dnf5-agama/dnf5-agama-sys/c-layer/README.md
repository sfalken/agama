## C-Layer on top of libdnf5

Thin C API on top of libdnf5, following the conventions of the libzypp one
(`zypp-agama-sys`). Both layers end up in the same binary, so every public
symbol and type here is prefixed with `dnf5_` / `Dnf5`.

- `/include` is the public C API. New headers must be added to `headers.h`.
- All public functions are `noexcept` and report errors through a `Dnf5Status`
  parameter.
