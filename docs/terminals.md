# Terminals

claude-title never writes to your terminal directly, because a title that lands
in the middle of Claude Code's output can garble the screen. How it sets the
title instead depends on the terminal.

## Ghostty on macOS

claude-title asks Ghostty to change the title through AppleScript.

- It needs Ghostty 1.4.0 or later. In an older version the tab gets no title.
- AppleScript has to be on in Ghostty. It is by default, unless your Ghostty
  config says `macos-applescript = false`.
- macOS may ask for Automation permission the first time.

Quitting Ghostty is safe: a title update never reopens it.

Ghostty on Linux works like [every other terminal](#every-other-terminal).

## Rex

A Rex tab shows the session's name, or the project folder if the session has no
name. Rex draws the status next to it, using what Claude Code reports.

If a tab shows a name but no status, look for
`CLAUDE_CODE_DISABLE_TERMINAL_TITLE` in your shell's own setup, such as an
`export` line in `~/.zshrc`. Set there, it also stops Claude Code from telling
Rex its status. Delete that line, open a new tab and start Claude Code again.
`claude-title install` puts the same name in `~/.claude/settings.json`, and
there it does no harm.

A few other things to know:

- claude-title needs a Rex with control API revision 11 or later.
- If you rename the tab while Claude Code is running, your name stays.
- When the session ends, the tab gets its earlier label back.
- A tab split into panes keeps its own label.
- Claude Code asks Rex one question at startup. If Rex takes more than two
  seconds to answer, that session shows no status. Restart Claude Code to try
  again.
- If claude-title can't reach the Rex server, the tab's label doesn't change.

## Every other terminal

claude-title hands the title to Claude Code, and Claude Code writes it along
with the rest of its output. This was checked with Claude Code 2.1.328.

`Working` has no spinner here, because each frame would mean running another
hook.

When you interrupt Claude, the title catches up about a second later.

### VS Code, tmux and screen

These don't always pass a title on to the tab.

- **VS Code** names a terminal tab after its process by default. To show the
  title instead, add this to your VS Code settings:

  ```json
  "terminal.integrated.tabs.title": "${sequence}"
  ```

- **tmux 3.3 or later** needs `set -g allow-passthrough on` in `~/.tmux.conf`.
  Then run `tmux source-file ~/.tmux.conf`. A pane can change the title only
  while you can see it.
- **GNU screen** passes the title on only while Claude Code's window is the one
  showing. In Ghostty on macOS, a tab running screen gets no title.

The [Claude Code docs](https://code.claude.com/docs/en/hooks#get-terminal-notifications-inside-tmux-or-gnu-screen)
say more about tmux and screen.
