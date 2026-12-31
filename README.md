# claude-title

claude-title shows what Claude Code is doing in your terminal's tab title, so
you can tell which session needs you without opening each tab.

| Tab title                    | What it means                                  |
| ---------------------------- | ---------------------------------------------- |
| `⠋ Working \| my-app`         | Claude is working                              |
| `⚠ Action required \| my-app` | Claude needs your approval or an answer        |
| `⧗ Waiting \| my-app`         | Claude is waiting for its own background tasks |
| `✳ Ready \| my-app`           | Claude is finished, and it's your turn         |

`my-app` is the folder you started Claude Code in. If you name a session with
`/rename`, the name comes first: `⠋ fix login | Working | my-app`.

It runs on macOS and Linux.

## Install

With Homebrew, on macOS or x86-64 Linux:

```sh
brew install tylerlaprade/tap/claude-title
```

Or with Cargo, on any Mac or Linux machine (Rust 1.88 or later):

```sh
cargo install claude-title
```

Then connect it to Claude Code:

```sh
claude-title install
```

Restart Claude Code, and the tab reads `✳ Ready | my-app` as soon as a session
starts. In Rex, it shows `my-app`, and Rex draws the status next to it.

`claude-title install` edits `~/.claude/settings.json`. It adds its own hooks
next to any you already have, and it turns off the titles Claude Code sets by
itself. The hooks store the full path to `claude-title`, so run
`claude-title install` again if you ever move it. With Homebrew on Linux, run it
after every upgrade too.

Instead of using Homebrew or Cargo, you can download an archive for your Mac or
x86-64 Linux machine from
[Releases](https://github.com/tylerlaprade/claude-title/releases). Unpack it and
move `claude-title` into a folder on your `PATH`. With the
[GitHub CLI](https://cli.github.com), you can check where the archive came from:
`gh attestation verify <file> --repo tylerlaprade/claude-title`.

## Terminals

| Terminal                     | What you get                                           |
| ---------------------------- | ------------------------------------------------------ |
| Ghostty 1.4 or later (macOS) | The titles above, with an animated spinner             |
| [Rex](https://www.superlogical.com/rex) | The session or folder name. [Rex draws the status itself](docs/terminals.md#rex) |
| Any other terminal           | The titles above, but `Working` has no spinner. VS Code and tmux [need a setting](docs/terminals.md#vs-code-tmux-and-screen) |

On macOS, versions of Ghostty before 1.4 get no title. The first time you use
claude-title in Ghostty, macOS may ask for permission to control Ghostty. Titles
need that permission.

[More about each terminal](docs/terminals.md)

## Good to know

- `Action required` appears about six seconds after Claude asks, so you won't
  see it if you answer right away.
- After you approve something, the title stays on `Action required` until that
  tool finishes. Claude Code doesn't announce the approval itself.
- A dev server or a `tail -f` left running in the background doesn't count as a
  background task, so the tab still says `Ready`. On Linux, this needs `lsof`,
  and it doesn't work if you've set `TMPDIR`.
- Other commands that never exit, such as `docker compose up` or a file watcher,
  keep the tab on `Waiting`.

See [how each status is decided](docs/statuses.md), or
[troubleshooting](docs/troubleshooting.md) if your title looks wrong.

## Uninstall

Remove the hooks first, while `claude-title` is still there to do it. This also
puts back your previous title setting, unless you've changed it since.

```sh
claude-title uninstall
```

Then run `brew uninstall claude-title` or `cargo uninstall claude-title`.

## License

GPL-3.0-only
