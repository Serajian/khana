# Git and pull requests

## Branches and commits

The Git panel shows your branches, how far each is from the main branch, and the last hundred commits. Click a commit to see which files it changed.

![The Git panel with three branches and an open commit](../assets/images/git.webp)

## Pull requests

The Pulls panel lists the open pull requests of a GitHub project and the open merge requests of a GitLab project.

![A pull request in Khana, with its files in the panel](../assets/images/pulls.webp)

Click one to read its changes in the same three views. It is read only: your branch and your files stay as they are.

Khana compares it with the branch it wants to go into. To see it against another one, choose that branch under **Compare with**, above the files. All branches of the server are in the list.

## Sign in

1. If you use [`gh`](https://cli.github.com) or [`glab`](https://gitlab.com/gitlab-org/cli) and are signed in there, there is nothing to do.
2. If the tool is installed but not signed in, press **Sign in**. Khana shows a code and opens the page where you enter it.
3. Without the tool, press **Use a token**. The token goes into the keychain of your system, not into a file.

A GitHub Enterprise or GitLab server of your own is recognised when `gh` or `glab` is signed in to it, or when its name contains `github` or `gitlab`.
