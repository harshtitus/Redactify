# PreToolUse guard for the Redactify Fixer agent.
#
# AGENTS.md rule 5 and the agent's own constraints say it does not commit, push
# or create branches unless the user asks. Prose alone does not stop a model that
# has `execute` in hand, so this hook enforces it deterministically.
#
# It returns `ask`, not `deny`. The rule is "unless asked", and `ask` keeps that
# escape hatch open while making the silent path impossible.
#
# Contract: JSON on stdin, JSON on stdout, exit 0. A non-zero exit would be a
# hard error rather than a decision, so every failure path here exits 0.

$ErrorActionPreference = 'Stop'

try {
    if (-not [Console]::IsInputRedirected) { exit 0 }
    $payload = [Console]::In.ReadToEnd()
    if (-not $payload) { exit 0 }

    # Matched against the whole payload rather than a named field: the command
    # text lives under tool_input, but the exact key differs per tool and can be
    # renamed. A string that merely mentions git commit trips this too, which is
    # why the decision is ask and not deny.
    $gitWrite = 'git\s+(?:commit|push|tag|merge|rebase|revert|cherry-pick|reset|filter-branch)\b' +
                '|git\s+branch\s+(?:-d|-D|--delete|-m|-M)\b' +
                '|git\s+(?:checkout|switch)\s+-[bBcC]\b' +
                '|git\s+worktree\s+(?:add|remove|prune)\b' +
                '|git\s+stash\s+(?:push|pop|drop|clear)\b'

    if ($payload -notmatch $gitWrite) { exit 0 }

    @{
        hookSpecificOutput = @{
            hookEventName            = 'PreToolUse'
            permissionDecision       = 'ask'
            permissionDecisionReason = 'AGENTS.md rule 5: the Redactify Fixer does not commit, push, create branches or otherwise write git history unless you ask it to.'
        }
    } | ConvertTo-Json -Depth 5 -Compress
    exit 0
} catch {
    exit 0
}
