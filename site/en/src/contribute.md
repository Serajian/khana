# Contribute

Bug reports, small fixes and new languages are all welcome. For a larger change, open an [issue](https://github.com/Serajian/khana/issues) first, so that nobody builds something twice.

## Report a problem

Say what you did, what happened, and which system you have. If the window stays empty or looks wrong, start Khana from a terminal with `KHANA_LOG=info khana` and add what it prints.

## Run it

```sh
git clone https://github.com/Serajian/khana
cd khana
KHANA_DATA=/tmp/khana cargo run
```

`KHANA_DATA` keeps your trial apart from the Khana you use every day. Rust installs the right version by itself, from `rust-toolchain.toml`.

## Before you send it

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

GitHub runs the same three on macOS and Linux for each pull request.

- A change in behaviour comes with a test. Tests in `core` use real repositories, tests in `src/ui/tests.rs` press keys in a window without a screen.
- The words in the window are in English, short, and say what happens.
- Windows is not supported, and that will not change.

## Good first changes

**A new agent.** Add its command to `AGENTS` in `src/core/processes.rs`.

**A new theme.** Copy one in `src/theme.rs` and change it. A test checks that every text can be read on its background.

**A new language.** Add its grammar to `src/core/syntax.rs` with an example in the test there. Look at the size of the app before and after: some grammars are several megabytes.

**A page here.** Each page has a pencil at the top that leads to its source. If you change a page in one language only, say so in the pull request.

## Pictures

The pictures in this guide are made by a test, from demo projects:

```sh
KHANA_SHOTS=/tmp/shots cargo test shots -- --ignored
```

It runs on a Mac and needs Go and `gopls`.

## This site

The guide is written in `site/en/src` and `site/fa/src`, the front page in `site/home`. To see your change:

```sh
site/build.sh
python3 -m http.server --directory site/book
```

It needs Python 3 and [mdBook](https://rust-lang.github.io/mdBook/) 0.5. The colours come from `src/theme.rs`, and a test compares the table of shortcuts with the app.

## Make a release

1. Set the version in `Cargo.toml`, run `cargo check` and commit.
2. `git tag v0.2.0 && git push origin v0.2.0`

GitHub builds the apps for both systems and puts them into a draft release. Try the files, then publish it by hand. From then on every installed Khana offers it.
