# Contribute to Khana

Bug reports, small fixes, themes, languages and better sentences are welcome. For a larger change, open an [issue](https://github.com/Serajian/khana/issues) first.

```sh
git clone https://github.com/Serajian/khana
cd khana
KHANA_DATA=/tmp/khana cargo run   # keeps your trial apart from the Khana you use
```

Before you send a pull request:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The rest is in the guide, in [English](https://serajian.github.io/khana/guide/contribute.html) and [Persian](https://serajian.github.io/khana/guide-fa/contribute.html): good first changes, where things are, how to report a problem, how the site and its pictures are made, and how a release is built.
