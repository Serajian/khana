# Follow the agents

Khana needs no plugin and no setup in your agent. It watches the files of every open project, except for those that `.gitignore` leaves out.

## Follow

Press **Follow** and Khana opens each file the moment an agent edits it, at the place of the edit. Open a file yourself and Follow stops, so nothing pulls you away while you read.

## Who made the edit

If exactly one known agent runs inside the project folder, Khana names it: *Edited by Claude Code, 2 min ago*. With none or several it only gives the time, because it cannot know.

Known are Claude Code, Codex, Gemini, Aider, Cursor, OpenCode, Copilot, Amp, Goose and Qwen Code.

## When an agent finishes

![A message that Codex finished in web-app, above the list of earlier ones](../assets/images/notifications.webp)

If a project gets no edits for ten seconds, its agent counts as finished. When that happens in a project that is not in front, you get a message with a button that leads straight to the changes. A long test run or a long thought can look the same as being finished. If that happens to you often, choose a longer time in [the settings](settings.md), or turn the messages off.
