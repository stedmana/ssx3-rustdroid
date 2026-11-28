# Windows: runs scripts/build-apk.sh with Git for Windows' bash.
#   .\scripts\build-apk.ps1 --iso "D:\Games\SSX 3 (USA).iso" [--install] ...
# Same options as build-apk.sh (--help lists them).
$ErrorActionPreference = 'Stop'
$candidates = @(
    "$env:ProgramFiles\Git\bin\bash.exe",
    "${env:ProgramFiles(x86)}\Git\bin\bash.exe",
    "$env:LOCALAPPDATA\Programs\Git\bin\bash.exe"
)
$git = Get-Command git -ErrorAction SilentlyContinue
if ($git) { $candidates += Join-Path (Split-Path (Split-Path $git.Source)) 'bin\bash.exe' }
$bash = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $bash) { throw 'Git for Windows is needed (it brings Git Bash): https://git-scm.com/download/win' }
# The script prints its progress on stderr: that is not an error.
$ErrorActionPreference = 'Continue'
& $bash (Join-Path $PSScriptRoot 'build-apk.sh').Replace('\', '/') @args
exit $LASTEXITCODE
