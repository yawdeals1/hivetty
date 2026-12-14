# Hivetty shell integration for PowerShell 7 / Windows PowerShell.
# Emits: OSC 9;9 (cwd), OSC 133 A/B (prompt), C (command executed), D;<exit> (command finished).
if ($global:__HivettyLoaded) { return }
$global:__HivettyLoaded = $true
$global:__HivettyOrigPrompt = $function:prompt
$global:__HivettyCmdRan = $false
$global:__HivettyAcctStamp = $null
$global:__HivettyAcctSet = @{}

# The workspace's Claude Code / Codex account (CLAUDE_CONFIG_DIR / CODEX_HOME) can change while
# this shell is open: Hivetty rewrites $env:HIVETTY_ACCOUNT_ENV, re-read here before each command.
function global:__HivettySyncAccounts {
    $f = $env:HIVETTY_ACCOUNT_ENV
    if (-not $f) { return }
    try {
        $t = [IO.File]::GetLastWriteTimeUtc($f)
        if ($t -eq $global:__HivettyAcctStamp) { return }
        $lines = [IO.File]::ReadAllLines($f)
        $global:__HivettyAcctStamp = $t
    } catch { return }
    foreach ($l in $lines) {
        $i = $l.IndexOf('=')
        if ($i -lt 1) { continue }
        $n = $l.Substring(0, $i); $v = $l.Substring($i + 1)
        $cur = "$([Environment]::GetEnvironmentVariable($n))"
        # set by hand since Hivetty last set it: leave it alone
        if ($global:__HivettyAcctSet.ContainsKey($n) -and $cur -ne $global:__HivettyAcctSet[$n]) { continue }
        if ($v) { [Environment]::SetEnvironmentVariable($n, $v) } else { [Environment]::SetEnvironmentVariable($n, $null) }
        $global:__HivettyAcctSet[$n] = $v
    }
}

function global:prompt {
    $ok = $?
    $code = $global:LASTEXITCODE
    __HivettySyncAccounts
    $e = [char]27; $st = "$e\"
    $out = ''
    if ($global:__HivettyCmdRan) {
        $exit = if ($ok) { 0 } elseif ($code) { $code } else { 1 }
        $out += "$e]133;D;$exit$st"
        $global:__HivettyCmdRan = $false
    }
    $loc = $executionContext.SessionState.Path.CurrentLocation
    if ($loc.Provider.Name -eq 'FileSystem') { $out += "$e]9;9;`"$($loc.ProviderPath)`"$st" }
    $out += "$e]133;A$st"
    $orig = if ($global:__HivettyOrigPrompt) { & $global:__HivettyOrigPrompt } else { "PS $($loc)> " }
    $global:LASTEXITCODE = $code
    "$out$orig$e]133;B$st"
}

# Mark command execution right after the line is read (same hook point VS Code uses).
if (Test-Path Function:\PSConsoleHostReadLine) {
    $global:__HivettyOrigReadLine = $function:PSConsoleHostReadLine
    function global:PSConsoleHostReadLine {
        $line = $global:__HivettyOrigReadLine.Invoke()
        __HivettySyncAccounts
        if (-not [string]::IsNullOrWhiteSpace($line)) {
            $global:__HivettyCmdRan = $true
            [Console]::Write("$([char]27)]133;C$([char]7)")
        }
        $line
    }
}
