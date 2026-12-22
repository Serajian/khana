# Khana v1 implementation plan

**Goal:** a light macOS and Linux desktop app for reading and reviewing the code that coding agents write.

**Architecture:** one crate. The modules in `src/core/` know nothing about the UI: they run git, diff text, colour code, watch files and talk to language servers. The modules in `src/ui/` draw with gpui and keep the state of the window in one `Khana` entity. Slow work runs on gpui's background executor and comes back to the entity as plain values.

**Tech stack:** Rust 1.100, gpui 0.3, the `git` command line, imara-diff, tree-sitter, alacritty_terminal, notify, sysinfo.

**Spec:** [SPEC.md](SPEC.md) (Persian) and the clickable [prototype](prototype/editor-mac.html). Where the two disagree, the spec wins.

## Global constraints

- macOS and Linux only. Any other system fails to compile, and the app checks again when it starts.
- Every project lives in one window. Only the open project runs a language server.
- Colours, sizes and fonts come from the spec: Inter for the interface, JetBrains Mono 13.5 px on 22 px lines for code.
- Khana never writes to a repository except when the user rejects, restores, saves an edit or commits.
- Interface text, code and commit messages are in English.

## Decisions the spec left open

| Question | Decision |
|---|---|
| Who made the edit? | Look for known agents (`claude`, `codex`, ...) running inside the project folder. Show the name only when exactly one is found. |
| What does the commit take? | Everything that differs from the last commit and was not rejected, new files included. |
| What does a pull request open? | Its own diff, read-only. The working tree is not touched. |
| How does sign-in work? | `gh` and `glab` sign in with the browser. A token is the last resort and goes to the system keychain. |
| What is the main branch base? | The merge base of `HEAD` and the main branch, so only this branch's own work is listed. |

## How a change is computed

1. Every project has a private index and object folder in Khana's data folder. `git add -A` runs against that index, so untracked files, renames and ignored files behave as in git, and nothing is written to the user's repository.
2. `git diff --cached -M --raw` between the base tree and that index gives the list of files and the id of each side.
3. The open file is read from disk and compared with its *review base*: the base text plus every accepted change. Accepting a change copies it into the review base, so it leaves the list. Rejecting writes the old lines to disk.
4. Before a reject or a restore, the file is read again. If the lines are no longer what the user saw, nothing is written.

## Files

| File | Job |
|---|---|
| `src/core/git.rs` | Run git: changes against a base, blobs, branches, log, commit, snapshots |
| `src/core/diff.rs` | Line hunks, word marks, folding, side-by-side pairs |
| `src/core/review.rs` | Accept, reject, restore, viewed marks |
| `src/core/syntax.rs` | Language of a file, colour spans, outline |
| `src/core/watch.rs` | Live file events without ignored folders |
| `src/core/processes.rs` | Known agents, working and finished states, memory and CPU for each project |
| `src/core/lsp.rs` | Language server client: diagnostics and definitions |
| `src/core/pulls.rs` | Pull requests through `gh`, `glab` or a token |
| `src/core/store.rs` | Settings and session on disk |
| `src/core/instance.rs` | One Khana for each data folder; a second one hands over its folders |
| `src/core/update.rs` | Newest release on GitHub, download, check, replacement of the installed app |
| `src/theme.rs`, `src/keymap.rs`, `src/icons.rs` | The eight themes, the shortcut sets, the icons |
| `src/ui/*.rs` | Window, tabs, panels, code view, palette, editor, terminal |

## Tasks

Each task ends with its tests passing, a commit and a push.

- [x] **1. Core review engine.** `git`, `diff`, `review`, `syntax`, `store`. Tests run against real repositories in temporary folders.
- [x] **2. Window and three views.** Project tabs, file tree, Changes panel, unified, side by side and code views, accept and reject, commit, themes, live updates.
- [x] **3. Moving around.** Palette, both keymaps and the custom one, groups with drag and drop, Follow, notifications, small edits, bookmarks, session restore.
- [x] **4. Tools.** Terminal, language servers with an install offer, Problems, Structure, go to definition.
- [x] **5. Around the code.** Git panel, Pulls panel, resource usage.
- [x] **6. Shipping.** Measured memory and size, macOS app, Linux AppImage, CI and release workflows.
- [x] **7. Documentation.** English and Persian README, contributing guide, documentation site.
- [x] **8. After the first builds.** A pull request compared with any branch, one Khana for each data folder, updates on request.

## Review focus

What the spec does not mention but people will meet, most likely first. Each line has a test in the task that owns the code.

1. The agent rewrites a file between drawing and pressing Reject: nothing may be lost (task 1).
2. A repository with no commit yet, a detached `HEAD`, or a folder that is not a repository: the app opens and says so (task 1).
3. A binary file, a file with invalid UTF-8, a very large file or a very long line: no freeze and no crash (tasks 1 and 2).
4. File names with spaces, quotes, newlines or Persian letters (task 1).
5. A build that writes thousands of ignored files: no refresh storm (task 2).
