# Accept, reject, commit

Every change has its own two buttons.

- **Accept** keeps the new code and takes the change off the list.
- **Reject** writes the old code back to the file.

Both can be taken back with **Restore**, which appears right after.

Before Khana writes to a file it reads it again. If those lines are no longer the ones you saw, because the agent was faster, nothing is written and Khana tells you.

## Commit

Write a message at the bottom of the Changes panel and press **Commit**. The commit takes every file that differs from the last commit, new files included. What you rejected is no longer in the files, so it is not in the commit either. A change you have not looked at yet **is** in it.

Your Git hooks, your signing key and your name apply as they do in a terminal. Your agent can also commit by itself: Khana notices and updates the list.
