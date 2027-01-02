# TinyASR in Loudpaper

This folder is [TinyASR](https://github.com/dkaraush/tinyasr) by dkaraush and Telegram, commit
`c2e03f26442ab2e4b9e14c3919a85eede2f86d84`, under the Apache License 2.0 (see [LICENSE](LICENSE)). It isn't Loudpaper's
own code. Loudpaper changed it in January 2027:

- `src/model.rs`: the decoder starts from an empty row, as it was trained to, so short phrases aren't lost. The fix is
  the one proposed in [TinyASR's issue 165](https://github.com/dkaraush/tinyasr/issues/165).
- `src/lib.rs`, `src/session.rs`, `src/file.rs`, `src/text.rs` and `src/tinypar.rs`: each word says how sure the model was
  of it.
- The interface for C, the web version and the training code are left out. `src/lib.rs` and `src/lid/mod.rs` no longer
  name them, and `Cargo.toml` is shorter.
