## Test repository

`repo` is a local repository, used by the tests, with three empty packages:
`agama-dnf5-test`, which requires `agama-dnf5-test-dep` and recommends
`agama-dnf5-test-extra`. It was generated with:

```
rpmbuild -bb agama-dnf5-test.spec
createrepo_c --no-database repo
```
