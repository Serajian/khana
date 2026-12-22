# How the code is built

Khana is one Rust program with two parts.

```text
src/
├── core/     git, diffs, files, processes. Knows nothing about the window
├── ui/       draws the window with gpui
├── keymap.rs commands and shortcuts
├── theme.rs  the eight themes
└── icons.rs
```

`core` runs without a window, so its tests work on real repositories in temporary folders. `ui` holds the state of the window in one value named `Khana` and gives slow work to background threads.

## From an edit to the screen

1. `watch.rs` hears that a file changed. Files that Git ignores make no noise.
2. `git.rs` adds the folder to Khana's own index and asks Git what differs from the base.
3. `document.rs` reads the open file. `diff.rs` finds the changed lines and the changed words in them, `syntax.rs` colours the text.
4. `project.rs` gets the result and `code.rs` draws the lines that are on screen, and only those.

## How accepting works

Khana compares the file on disk with a **review base**: the old text plus every change you have accepted. Accepting copies the new lines into the review base, so the two sides agree there and the change is gone. Rejecting does the opposite and copies the old lines into the file. `review.rs` holds both.

## Where to find things

| You want to change | Look in |
|---|---|
| a colour or a theme | `src/theme.rs` |
| a shortcut | `src/keymap.rs` |
| the colours of a language | `src/core/syntax.rs` |
| a language server | `src/core/lsp.rs` |
| the names of known agents | `src/core/processes.rs` |
| a panel on the left | `src/ui/side.rs`, `history.rs`, `pulls.rs` |
| buttons, checkboxes, links | `src/ui/kit.rs` |

## Why these parts

- **gpui** draws with the graphics card and needs no browser engine. That keeps the app at about 22 MB.
- **The `git` program** instead of a library: hooks, signing, renames and `.gitignore` behave as in your terminal.
- **tree-sitter** still colours code that is half written, which is what an agent leaves for a moment.
- **SQL has its own small scanner.** Its grammar was larger than all the others together.
