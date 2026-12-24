# Start here

Khana is a desktop app for reading and reviewing code that Claude Code, Codex and other agents write. The agent works in its own terminal. Khana watches the project folder, shows every edit as it lands, and lets you keep or undo each one.

![A changed Go file in Khana, with the file tree on the left](../assets/images/main.webp)

## Install

Download the file for your system from [the website](../index.html#get). Older versions are on the [releases page](https://github.com/Serajian/khana/releases). You can also [build it yourself](#build-it-yourself).

### macOS

1. Open `Khana-…-macos-….dmg` and drag **Khana** to Applications. `aarch64` is for Apple silicon, `x86_64` for Intel.
2. Open it once from Applications. macOS says **“Khana” Not Opened**, because the app is not signed by a registered Apple developer. Press **Done**, not **Move to Trash**.
3. Open **System Settings → Privacy & Security**, scroll down and press **Open Anyway**.

You do this only for a file from the browser. An [update](#updates) from inside Khana opens without it.

With [Homebrew](https://brew.sh) you need none of these steps:

```sh
brew install --cask serajian/tap/khana
```

Homebrew checks the file against its checksum. Then it takes away the mark that macOS puts on downloads, so macOS does not ask.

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

It uses the libraries of your system. If it says that `libxkbcommon-x11.so.0` is missing, install the package `libxkbcommon-x11-0` on Debian and Ubuntu, or `libxkbcommon-x11` on Fedora and Arch.

Khana draws with the graphics card and needs a Vulkan or OpenGL driver, which desktop systems already have.

If the window stays black, the Vulkan driver is the likely cause. This makes Khana use OpenGL instead:

```sh
VK_ICD_FILENAMES=/none ./Khana-*.AppImage
```

### Updates

Once a day Khana looks for a new version. When there is one, it tells you in the corner of the window. Press **Update**, go on working, and press **Restart** when it suits you. You can [switch this off](settings.md#updates).

![The message about a new version in the corner, and the same news in the status bar](../assets/images/update.webp)

**Later** closes the message for a day. The status bar at the bottom goes on showing the new version, and a click on it installs it. The version you have is at the right end of the same bar.

To look right now, choose **Khana → Check for Updates…** in the menu bar of a Mac, or **Check now** in the settings.

If macOS does not let Khana replace itself, allow it under **Privacy & Security → App Management**, or put the new version in its place by hand.

### Build it yourself

You need [Rust](https://rustup.rs) and git. On a Mac you also need the Xcode command line tools, on Debian or Ubuntu the packages that `packaging/linux-packages.sh` installs.

```sh
git clone https://github.com/Serajian/khana
cd khana
cargo run --release
```

## Your first review

1. Press **Open a project folder** and choose a folder with a Git repository. You can also start Khana with a folder: `khana ~/code/api-server`. If Khana is open already, the folder opens there.
2. Let your agent work in that folder.
3. Press <kbd>F7</kbd>. Khana opens the first changed file at its first change. Each press goes one change further, and on into the next file.
4. Press **Accept** to keep a change or **Reject** to put the old code back.
5. Write a message in the Changes panel and commit.

Khana starts with the JetBrains shortcuts. The VS Code set and your own set are in [the settings](settings.md).
