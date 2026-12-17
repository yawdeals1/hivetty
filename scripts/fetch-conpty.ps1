<#
.SYNOPSIS
  Fetch the ConPTY that Hivetty ships (conpty.dll + OpenConsole.exe from Microsoft's
  Microsoft.Windows.Console.ConPTY NuGet package, the same ConPTY Windows Terminal uses).

.DESCRIPTION
  Windows' built-in ConPTY tops out around 0.4-1 MB/s and drops Sixel images; the packaged one is
  several times faster and passes them through. The package is pinned by version and SHA-256,
  and both files must carry a valid Microsoft Authenticode signature.

  Output: <Dest>\conpty.dll and <Dest>\OpenConsole.exe (default: src-tauri\binaries\conpty).
  release.ps1 runs this; for a debug build run it with -Dest target\debug\conpty.
#>
param(
    [string]$Dest
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Dest) { $Dest = Join-Path $root 'src-tauri\binaries\conpty' }

$version = '1.25.261109001'
$sha256 = '3D77F535DF848E44225C2A8912AC844FECB23F3057732B639F3034B587496F09'
$files = [ordered]@{
    'runtimes/win-x64/native/conpty.dll'         = 'conpty.dll'
    'build/native/runtimes/x64/OpenConsole.exe' = 'OpenConsole.exe'
}

$cache = Join-Path $root 'target\conpty'
New-Item -ItemType Directory -Force $cache, $Dest | Out-Null
$pkg = Join-Path $cache "microsoft.windows.console.conpty.$version.nupkg"
if (-not (Test-Path $pkg) -or (Get-FileHash $pkg -Algorithm SHA256).Hash -ne $sha256) {
    $url = "https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/$version/microsoft.windows.console.conpty.$version.nupkg"
    Write-Host "Downloading ConPTY $version"
    Invoke-WebRequest -UseBasicParsing $url -OutFile $pkg
}
$hash = (Get-FileHash $pkg -Algorithm SHA256).Hash
if ($hash -ne $sha256) {
    Remove-Item $pkg -Force
    throw "ConPTY package hash mismatch: got $hash, expected $sha256"
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($pkg)
try {
    foreach ($entry in $files.Keys) {
        $e = $zip.GetEntry($entry)
        if (-not $e) { throw "ConPTY package has no $entry" }
        $out = Join-Path $Dest $files[$entry]
        [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $out, $true)
        $sig = Get-AuthenticodeSignature $out
        if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
            Remove-Item $out -Force
            throw "$($files[$entry]) is not signed by Microsoft ($($sig.Status))"
        }
    }
} finally {
    $zip.Dispose()
}
Write-Host "ConPTY $version -> $Dest"
