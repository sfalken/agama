## Sys Crate for Agama dnf5

Low level FFI bindings to the agama-dnf5 c layer.

How to regenerate bindings ( using bindgen-cli ):

```
bindgen --merge-extern-blocks headers.h -o src/bindings.rs -- -I../../c-layer/include
```
