# Start here

Khana is a desktop app for reading and reviewing code that Claude Code, Codex and other agents write. The agent works in its own terminal. Khana watches the project folder, shows every edit as it lands, and lets you keep or undo each one.

![A changed Go file in Khana, with the file tree on the left](../assets/images/main.webp)

## Install

Download the file for your system from the [releases page](https://github.com/Serajian/khana/releases). If there is no release yet, [build it yourself](#build-it-yourself).

### macOS

1. Unpack `Khana-…-macos-….zip` and move **Khana** to Applications. `aarch64` is for Apple silicon, `x86_64` for Intel.
2. Open it once. macOS refuses, because the app is not signed by a registered Apple developer.
3. Open **System Settings → Privacy & Security**, scroll down and press **Open Anyway**.

You do this only once for each version.

### Linux

The AppImage runs without installing:

```sh
chmod +x Khana-*.AppImage
./Khana-*.AppImage
```

The `.tar.gz` holds the same program with an icon and a menu entry. Unpack it into `~/.local`:

```sh
tar -xzf khana-*.tar.gz --strip-components=1 -C ~/.local
```

Khana draws with the graphics card and needs a Vulkan or OpenGL driver, which desktop systems already have.

If the window stays black, the Vulkan driver is the likely cause. This makes Khana use OpenGL instead:

```sh
VK_ICD_FILENAMES=/none ./Khana-*.AppImage
```

### Build it yourself

You need [Rust](https://rustup.rs) and git. On a Mac you also need the Xcode command line tools, on Debian or Ubuntu the packages that `packaging/linux-packages.sh` installs.

```sh
git clone https://github.com/Serajian/khana
cd khana
cargo run --release
```

## Your first review

1. Press **Open a project folder** and choose a folder with a Git repository. You can also start Khana with a folder: `khana ~/code/api-server`.
2. Let your agent work in that folder.
3. Press <kbd>F7</kbd>. Khana opens the first changed file at its first change. Each press goes one change further, and on into the next file.
4. Press **Accept** to keep a change or **Reject** to put the old code back.
5. Write a message in the Changes panel and commit.

Khana starts with the JetBrains shortcuts. The VS Code set and your own set are in [the settings](settings.md).
