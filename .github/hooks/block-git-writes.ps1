# PreToolUse guard for the Redactify agents.
#
# AGENTS.md hard rules 6 and 11 say agents do not write git history or delete
# files unless the owner asks. Prose alone does not stop a model that has
# `execute` in hand, so this hook makes the silent path visible.
#
# It returns `ask`, not `deny`: the rule is "unless asked". It is a safety net,
# not a sandbox. It does not see inside scripts, and does not catch every way to
# overwrite a file.
#
# Contract: JSON on stdin, JSON on stdout, exit 0. A payload it cannot read is
# searched as plain text. The decision is written both at the top level (Copilot)
# and under hookSpecificOutput (VS Code local, Claude format).
#
# Check it: powershell -NoProfile -File .github/hooks/block-git-writes.ps1 -SelfTest

param([switch]$SelfTest)

$ErrorActionPreference = 'Stop'

# `git`, then any global options such as `-C <path>` or `--no-pager`.
$git = '\bgit(?:\.exe)?["'']?(?:\s+(?:-c\s+(?:"[^"]*"|''[^'']*''|\S+)|--?[a-z][^\s]*))*\s+'
# Where a command name can start. `"` covers a payload searched as plain text.
$start = '(?:^|[;&|({"\r\n]|\bxargs\s|\bcmd(?:\.exe)?\s+/c\s)\s*'

$risky = @(
    ($git + '(?:add|commit|push|tag|merge|rebase|revert|cherry-pick|reset|restore|clean|rm|mv|am|checkout|switch|filter-branch|update-ref)\b(?!-)'),
    ($git + 'stash\b(?!\s+(?:list|show)\b)'),
    ($git + 'branch\s+(?!-(?:a|r|v|vv|l)\b|--(?:list|all|remotes|show-current|contains|merged|no-merged|format|sort)\b)[^\s;&|]'),
    ($git + 'worktree\s+(?:add|remove|prune|move)\b'),
    '\b(?:Remove-Item|Move-Item|Rename-Item|Clear-Content)\b',
    '::Delete\(',
    '\bfind\b[^;&|]*\s-delete\b',
    ($start + '(?:rm|del|erase|rd|rmdir|ri|mv)\s')
) -join '|'

# The command in a payload. The key differs per harness: `tool_input.command`
# or `toolArgs`, which can itself be JSON text. Anything else is searched whole.
function Get-CommandText([string]$Payload) {
    try {
        $data = $Payload | ConvertFrom-Json
        $toolArgs = if ($data.tool_input) { $data.tool_input } else { $data.toolArgs }
        if ($toolArgs -is [string]) { $toolArgs = $toolArgs | ConvertFrom-Json }
        if ($toolArgs.command -is [string]) { return $toolArgs.command }
    } catch { }
    return $Payload
}

function Test-Risky([string]$Payload) { (Get-CommandText $Payload) -match $risky }

if ($SelfTest) {
    $ask = 'git commit -m x', 'git -C . commit -m x', 'git -C "a b" push', 'git --no-pager reset --hard',
        'git stash', 'git stash pop', 'git clean -fd', 'git restore .', 'git checkout -- a', 'git branch new',
        'git branch -D old', 'git worktree add x', 'cd a; rm -rf b', 'Remove-Item a', 'ls | Remove-Item',
        'cmd /c del a', "ls`nrm a", '[IO.File]::Delete("a")', 'find . -name x -delete'
    $allow = 'git status --short', 'git diff HEAD --stat', 'git show HEAD', 'git log --oneline', 'git archive HEAD',
        'git stash list', 'git branch', 'git branch -a', 'git branch --show-current', 'git merge-base a b',
        'git --no-pager diff', 'cargo test model', 'npm run format:check', '.\tools\verify_all.ps1 -Quick'
    $wrong = 0
    foreach ($case in @($ask | ForEach-Object { , @($_, $true) }) + @($allow | ForEach-Object { , @($_, $false) })) {
        $arguments = @{ command = $case[0] }
        $payloads = @{ tool_input = $arguments }, @{ toolArgs = $arguments }, @{ toolArgs = ($arguments | ConvertTo-Json) }
        foreach ($payload in $payloads) {
            if ((Test-Risky ($payload | ConvertTo-Json -Depth 5)) -ne $case[1]) {
                $wrong++
                "WRONG (expected ask=$($case[1])): $($case[0])"
            }
        }
    }
    if (-not (Test-Risky 'not json: git commit')) { $wrong++; 'WRONG: unreadable payload' }
    if ($wrong) { "SELF-TEST FAIL ($wrong)"; exit 1 }
    "SELF-TEST PASS ($($ask.Count + $allow.Count) commands)"
    exit 0
}

if (-not [Console]::IsInputRedirected) { exit 0 }
$payload = [Console]::In.ReadToEnd()
if (-not $payload -or -not (Test-Risky $payload)) { exit 0 }

$reason = 'AGENTS.md hard rules 6 and 11: agents do not write git history, or discard, move or delete files, unless you ask them to.'
@{
    permissionDecision       = 'ask'
    permissionDecisionReason = $reason
    hookSpecificOutput       = @{
        hookEventName            = 'PreToolUse'
        permissionDecision       = 'ask'
        permissionDecisionReason = $reason
    }
} | ConvertTo-Json -Depth 5 -Compress
exit 0
