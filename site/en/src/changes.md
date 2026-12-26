# Read the changes

## Three views

**Unified** shows old and new lines in one column. **Side by side** puts them next to each other, and both sides scroll together. **Code** shows the file as it is now, without the old lines.

![The same file with the old code on the left and the new code on the right](../assets/images/side-by-side.webp)

A changed line has a soft background and the words that changed inside it a stronger one. Lines that did not change are folded, except for three around each change. Click a fold to open it.

## The Changes panel

The panel lists every file that differs from the point you compare with.

![The Changes panel with five files in their folders, one of them viewed](../assets/images/changes.webp)

| Letter | Meaning |
|---|---|
| **M** | changed |
| **A** | new |
| **D** | deleted |
| **R** | renamed |

Tick **Viewed** when you are done with a file. If the agent edits it again, the tick goes away and the file says **Again** or, in the list by time, **Changed again**.

**Sort by** has two choices. **Folder** shows the files in their folders, like the Project panel. Next to a folder you see how many of its files you have viewed, and a click closes or opens it. A folder that holds nothing but one other folder shares a row with it. **Time** shows one list with the newest edit first.

The keys of **Changes** (<kbd>⌘0</kbd> on a Mac with JetBrains keys) open the first changed file, or stay with the one you were reading. From there the up and down arrows show the next file and the one before, <kbd>Space</kbd> ticks a file and <kbd>Enter</kbd> edits it. The left arrow goes to the folder of the file and then closes it, the right arrow opens it again. A right-click on a file, here or in the Project panel, offers to edit it, tick it, copy its path or show it in its folder.

## Compare with

- **Last commit** shows what is not committed yet.
- **Main branch** shows the work of your whole branch. Khana compares with the commit where the branch began, so new commits on main do not show up.
- **Start of agent's work** shows what happened since you pressed **Count from now**. Press it before you give an agent its task, and earlier edits stay out of the list.

## Bookmarks

Bookmark a change to come back to it. The Bookmarks panel lists them all.

## Edit a file {#edit}

Press **Edit** or <kbd>F4</kbd>, or double-click a file in the Changes or Project panel. The cursor starts at the change you were looking at.

![A file being edited, with the menu of a file in the Changes panel](../assets/images/edit.webp)

You do not have to save. Half a second after you stop typing, Khana writes the file, and your edit is in Changes. The top line says **Editing, saved**. The Git panel counts it under **Not committed yet** until you commit.

- **Done**, <kbd>Esc</kbd> or <kbd>F4</kbd> goes back to reading. So does opening another file.
- **Cancel** puts back the text from before this edit.

If the agent changes the file while you write, Khana takes its text into the editor when yours is saved. If yours is not saved yet, Khana says so and overwrites nothing.
