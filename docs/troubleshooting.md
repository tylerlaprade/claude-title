# Troubleshooting

## The title doesn't change at all

Work through these in order:

1. Restart Claude Code. Sessions that were open during the install may not have
   the hooks yet.
2. Run `claude-title install` again. The hooks store the full path to
   `claude-title`, so they stop working if it moves. If you installed with
   Homebrew on Linux, do this after every upgrade, because the stored path
   includes the version number.
3. Check that you're running `claude` interactively in a terminal. `claude -p`
   and the Agent SDK don't get titles.
4. If you set `CLAUDE_CONFIG_DIR`, copy the hooks and the `env` entry from
   `~/.claude/settings.json` into your own settings file. claude-title only
   edits the one in `~/.claude`, so `claude-title uninstall` won't remove your
   copies. Delete them yourself if you uninstall.
5. In Ghostty on macOS, check that you have version 1.4.0 or later, that your
   config doesn't say `macos-applescript = false`, and that your terminal is
   allowed to control Ghostty in System Settings > Privacy & Security >
   Automation.
6. In VS Code, tmux or screen, check
   [what each one needs](terminals.md#vs-code-tmux-and-screen).

In Ghostty and Rex, claude-title keeps retrying while the session is open, so
the title usually appears by itself once the cause is fixed.

## A Rex tab shows no status

Your shell may be setting a variable that turns the status off.
[Here's what to look for](terminals.md#rex).

## The tab stays on Waiting

Claude started something in the background that hasn't ended.
[Some commands that never end](statuses.md#waiting) hold the title there until
you stop them.

claude-title uses `lsof` to recognize a dev server. macOS includes it. On
Linux, install it if it's missing, or every background command will hold
`Waiting`. The same happens if you've set `CLAUDE_CODE_TMPDIR`, or `TMPDIR` on
Linux, because claude-title looks for Claude Code's temporary files in `/tmp`.

## The tab doesn't say Action required

Claude Code reports a prompt only after you've typed nothing for about six
seconds. Until then the title doesn't change.

## "claude-title needs a new hook"

You upgraded from 0.1.20 or earlier. Run `claude-title install` once, then
restart Claude Code.

## Reading the log

The background process that sets the title writes its errors to one log file per
terminal, such as `ttys003.log`:

```sh
tail "${TMPDIR:-/tmp}/claude-title-$(id -u)"/*.log
```

To find out which log belongs to a tab, quit Claude Code there and run `tty`. On
Linux, `/dev/pts/3` is `pts_3.log`. If there's no log, that process never
started, so go back to the [first list](#the-title-doesnt-change-at-all).

If the log doesn't explain it,
[open an issue](https://github.com/tylerlaprade/claude-title/issues) and include
what it says.
