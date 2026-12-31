# How each status is decided

In Rex, the tab shows only a name, and Rex decides the status. See
[Terminals](terminals.md#rex).

## Working

Claude is working on your prompt. Interrupting it changes the title to `Ready`.

## Action required

Claude has asked for your approval, or asked you a question.

- The title changes once you've typed nothing for about six seconds, because
  that's when Claude Code sends its notification. If you answer sooner, the
  title never says `Action required`.
- After you approve, the title stays until the approved tool finishes. Claude
  Code doesn't report the approval itself.
- A subagent's permission prompt counts too. Nothing else a subagent does
  changes the title while Claude is working.
- If several prompts are open, the title stays until the last one is settled.
- A form that an MCP server opens doesn't change the title.

## Waiting

Claude has ended its turn, but something it started in the background is still
running and will wake it up: a subagent, a workflow, a monitor, an MCP task or a
shell command.

Some background shell commands never finish, so waiting for them makes no
sense. claude-title ignores a command when:

- it, or a process it started, is listening on a TCP port, as a dev server does
- it's only a `tail`, such as `tail -f app.log`

Any other command that never exits keeps the tab on `Waiting`. That includes a
file watcher that doesn't open a port. It also includes `docker compose up`,
because Docker opens the ports in a process outside the command's own.

claude-title checks background commands again every two seconds. The title
changes to `Ready` a few seconds after you kill the last one, or after a slow
server finally starts listening. It doesn't recheck while a subagent, workflow,
monitor or MCP task is also running.

Agent teammates, cloud sessions and the monitors Claude Code keeps on artifacts
you've published don't count.

## Ready

Claude has finished, it stopped on an error, you interrupted it, or the session
has just started.

## Names

A name you set with `/rename` goes before the status. Forking a conversation can
make Claude Code generate a name, and claude-title can't tell that apart from
one you chose.
