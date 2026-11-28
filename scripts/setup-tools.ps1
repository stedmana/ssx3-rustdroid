# Windows: installs what the build needs (scripts/setup-tools.sh, in Git Bash).
#   .\scripts\setup-tools.ps1 [--yes] [--dry-run]
# Git for Windows is the one thing needed first (it brings Git Bash); this
# offers to install it with winget when it is missing.
$ErrorActionPreference = 'Stop'
function Find-Bash {
    $candidates = @(
        "$env:ProgramFiles\Git\bin\bash.exe",
        "${env:ProgramFiles(x86)}\Git\bin\bash.exe",
        "$env:LOCALAPPDATA\Programs\Git\bin\bash.exe"
    )
    $git = Get-Command git -ErrorAction SilentlyContinue
    if ($git) { $candidates += Join-Path (Split-Path (Split-Path $git.Source)) 'bin\bash.exe' }
    $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}
$bash = Find-Bash
if (-not $bash) {
    if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
        throw 'Git for Windows is needed first (it brings Git Bash): https://git-scm.com/download/win'
    }
    $answer = Read-Host 'Git for Windows is needed first. Install it with winget? [y/N]'
    if ($answer -notmatch '^(y|yes)$') { throw 'Install Git for Windows (https://git-scm.com/download/win) and run this again.' }
    winget install -e --id Git.Git --accept-package-agreements --accept-source-agreements
    $bash = Find-Bash
    if (-not $bash) { throw 'Git is installed, but this window cannot see it yet: open a new terminal and run this again.' }
}
# The script prints its progress on stderr: that is not an error.
$ErrorActionPreference = 'Continue'
& $bash (Join-Path $PSScriptRoot 'setup-tools.sh').Replace('\', '/') @args
exit $LASTEXITCODE
