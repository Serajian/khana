# What Khana touches

A review tool sits next to work that is not committed yet. This page lists everything it writes and everyone it talks to.

## Your repository

Khana writes to your repository only when you

- press **Reject** or **Restore**,
- save an edit,
- press **Commit**.

To find the changes it has to run `git add`, and that would normally touch your index. So Khana runs it against an index and an object folder of its own, outside your repository. Your staged files stay as they are, and `git status` in your terminal never sees Khana.

A pull request is fetched into that same folder. It creates no branch, no remote and no `FETCH_HEAD` in your repository.

## Your files

Before every write, Khana reads the file again and compares it with what was on your screen. If they differ, it writes nothing.

## The network

Khana sends no statistics and does not look for updates. It connects only for these:

| When | To whom |
|---|---|
| The Pulls panel is open | GitHub and GitLab, through `gh`, `glab` or `curl` |
| You open a pull request | the server of that repository, through `git` |
| You press Install for a language server | the package server of that language |

Language servers and the programs in your terminal do what they always do.

## Keys and tokens

If you give Khana a token, it goes into the macOS keychain or into the Secret Service on Linux. It is never written to a file and never appears in the arguments of a command.

## What it keeps

Settings, the list of projects, your accepted changes and **Viewed** marks are in [one folder](settings.md#where-settings-are-kept). Delete it and Khana starts from the beginning. Your repositories do not notice.
