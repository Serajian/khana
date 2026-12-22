# Read the changes

## Three views

**Unified** shows old and new lines in one column. **Side by side** puts them next to each other, and both sides scroll together. **Code** shows the file as it is now, without the old lines.

![The same file with the old code on the left and the new code on the right](../assets/images/side-by-side.webp)

A changed line has a soft background and the words that changed inside it a stronger one. Lines that did not change are folded, except for three around each change. Click a fold to open it.

## The Changes panel

The panel lists every file that differs from the point you compare with.

![The Changes panel with four files, one of them viewed](../assets/images/changes.webp)

| Letter | Meaning |
|---|---|
| **M** | changed |
| **A** | new |
| **D** | deleted |
| **R** | renamed |

Tick **Viewed** when you are done with a file. If the agent edits it again, the tick goes away and the file says **Changed again**.

Files are sorted by folder, or by time with the newest edit first.

## Compare with

- **Last commit** shows what is not committed yet.
- **Main branch** shows the work of your whole branch. Khana compares with the commit where the branch began, so new commits on main do not show up.
- **Start of agent's work** shows what happened since you pressed **Count from now**. Press it before you give an agent its task, and earlier edits stay out of the list.

## Bookmarks and small edits

Bookmark a change to come back to it. The Bookmarks panel lists them all.

**Edit** opens the file for a small correction. If the agent changed the file while you were typing, Khana says so and does not overwrite it.
