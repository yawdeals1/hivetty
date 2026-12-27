<#
.SYNOPSIS
  Every automated check: UI types, build and tests, and the Rust tests. CI runs it on each push and
  pull request, and scripts\release.ps1 runs it before it builds anything users could install.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    # The app embeds ui\dist when it compiles, so the UI comes first. (`build` also checks types.)
    pnpm --filter hivetty-ui build
    if ($LASTEXITCODE -ne 0) { throw 'UI build or type check failed' }
    pnpm --filter hivetty-ui test
    if ($LASTEXITCODE -ne 0) { throw 'UI tests failed' }
    cargo test --workspace --locked
    if ($LASTEXITCODE -ne 0) { throw 'Rust tests failed' }
} finally {
    Pop-Location
}
Write-Host '== all checks passed'
