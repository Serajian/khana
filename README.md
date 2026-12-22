<p align="center">
  <a href="https://serajian.github.io/khana/"><img src="assets/logo/hero.svg" width="100%" alt="Khana. Read every change before you keep it. For macOS and Linux."></a>
</p>

<p align="center">
  <a href="https://serajian.github.io/khana/">Website</a> ·
  <a href="https://serajian.github.io/khana/guide/">Guide</a> ·
  <a href="#install">Install</a> ·
  <a href="CONTRIBUTING.md">Contribute</a> ·
  <a href="README.fa.md">فارسی</a>
</p>

Khana is a light desktop app for reading and reviewing the code that Claude Code, Codex and other agents write. The agent works in its own terminal. Khana watches the project folder, shows every edit as it lands, and lets you keep it or put the old code back.

![A Go file in Khana. Changed lines are marked, and every change can be accepted or rejected.](docs/images/main.webp)

## What it does

- **Shows changes three ways.** In one column, side by side, or as plain code, with the changed words marked inside the line. <kbd>F7</kbd> goes to the next change, also into the next file.
- **Accept or reject each change.** Restore brings back what you decided. A commit takes everything you did not reject.
- **Follows the agents.** Each file opens as it is edited, and you get a message when an agent in another project is done.
- **Keeps many projects in one window,** as tabs you can put into groups.
- **Reads pull requests** from GitHub and GitLab, compared with any branch you choose, without touching yours.
- **Finds** files, symbols, text and commands with one key, using JetBrains or VS Code shortcuts.
- **Works from the keyboard.** Every command has keys, you can change each of them, and every button tells you its own.
- **Has the rest at hand:** a terminal for each project, error marks and go to definition from language servers, the Git history, and eight themes.

| Side by side | Pull requests |
|---|---|
| ![The old code on the left, the new code on the right](docs/images/side-by-side.webp) | ![A pull request open for reading](docs/images/pulls.webp) |
| **Memory and CPU of every project** | **Paper, one of the eight themes** |
| ![What each project, terminal and language server uses](docs/images/resource-usage.webp) | ![The same window in a light theme](docs/images/theme-paper.webp) |

## What it leaves alone

Khana writes to your repository only when you reject, restore, edit or commit. It compares in a folder of its own, so your index stays as you staged it. Before each write it checks that the file is still the one you saw. It has no account and sends no statistics. Once a day it asks GitHub for the newest version, and you can switch that off. The guide lists [everything it touches](https://serajian.github.io/khana/guide/safety.html).

## Install

**[Download Khana](https://serajian.github.io/khana/#get)** for your system. Older versions are on the [releases page](https://github.com/Serajian/khana/releases). There are builds for Macs with Apple silicon and Intel, and for Linux as AppImage and `tar.gz`. When there is a new version, Khana tells you and installs it with one press on **Update**.

On a Mac you can also use Homebrew:

```sh
brew install --cask serajian/tap/khana
```

> [!NOTE]
> The apps are not signed. If you downloaded Khana for the Mac yourself, open it once, press **Done**, then allow it in **System Settings → Privacy & Security → Open Anyway**.

To build it yourself you need git, [Rust](https://rustup.rs) and, on a Mac, the Xcode command line tools. On Debian and Ubuntu run `packaging/linux-packages.sh` first.

```sh
git clone https://github.com/Serajian/khana
cd khana
cargo run --release
```

The app is about 22 MB. On a Mac with ten small test projects open it took about 80 MB of memory at rest and 171 MB at its peak, without the language server.

## Contribute

Khana is one Rust program. `src/core` knows git, diffs and files, and `src/ui` draws the window with [gpui](https://crates.io/crates/gpui). A new theme, a new agent or a better sentence in the guide is a good first change. [CONTRIBUTING.md](CONTRIBUTING.md) shows how to start, and [how the code is built](https://serajian.github.io/khana/guide/code.html) shows where things are.

## License

[MIT](LICENSE). The fonts Inter, JetBrains Mono, Archivo Black and Vazirmatn have the SIL Open Font License.
