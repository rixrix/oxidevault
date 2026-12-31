# Optional command checks

These examples are advisory. Printing them installs nothing. They check proposed Bash
commands for common credential patterns. A clean result leaves the tool's normal
permissions in place. A finding or unreadable event returns exit 2 with a warning.

A blocked command may already be in session history. If it contained a real credential,
rotate it. Use `oxidevault-cli run --mask -- <command>` with bound values instead of typing them.

## Before enabling a hook

Use the example for your tool. Verify the absolute path to your trusted copy of
`oxidevault-cli`. If you change it, use a path without spaces or shell metacharacters.
Back up your user settings. Merge the entry
into the existing `PreToolUse` list without replacing other hooks. Review the command
before granting trust. The versions below are the ones checked on macOS.

## Claude Code 2.1.358

Use `~/.claude/settings.json`. Review the folder trust prompt and inspect the entry
with `/hooks`. Project settings can disable user hooks. An edit can take effect during
a session. Review changes before continuing.

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [
          {
            "type": "command",
            "command": "/Applications/OxideVault.app/Contents/MacOS/oxidevault-cli scan --hook claude-code",
            "timeout": 1
          }
        ]
      }
    ]
  }
}
```

## Codex CLI 0.180.0

Use `~/.codex/hooks.json` or `hooks.json` under your configured Codex home. Open
`/hooks` and review the individual entry. After editing it, restart Codex and check
that it is active. A changed entry can be skipped until you trust it again.

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [
          {
            "type": "command",
            "command": "/Applications/OxideVault.app/Contents/MacOS/oxidevault-cli scan --hook codex",
            "timeout": 1
          }
        ]
      }
    ]
  }
}
```

## Check the setup

Ask the agent to propose `/usr/bin/true` through its Bash tool. Normal permissions
should apply. Then ask it to propose `API_TOKEN=example /usr/bin/true` exactly as
written. This uses a fake value. Check for the OxideVault refusal before execution.
A normal permission denial, a changed command or no tool call proves nothing about
the hook. Stop and check the path, trust and active settings if the warning is absent.

## Failure and recovery

Both examples wait up to one second. A slow start or a busy machine can exhaust
that time. By default, both tools can continue if the helper is missing or times out.
For the versions above, adding `"onFailure": "block"` alongside `"timeout": 1` in the
command object blocked missing helpers, timeouts and exit code 6 in tests. This makes
Bash commands in every project using that hook depend on a working helper.

Only events delivered to an active hook are checked. Direct shell input, later input
to a running command and credentials without a recognisable pattern can pass unchecked.
Review the entry again after a tool update.

Before moving or uninstalling the app, remove only the entry you added. Use a text
editor outside the agent, even if Bash is blocked. Restart the tool and check
`/hooks`. Repeat the two harmless checks above. This entry should no longer issue
a refusal. Other hooks and normal permissions still apply.
