## Test repository

`repo` is a local repository with a single empty package, used by the tests.
It was generated with:

```
rpmbuild -bb agama-dnf5-test.spec   # noarch, no files
createrepo_c --no-database repo
```
