<#
.SYNOPSIS
    Builds, tests and publishes a WinSpeedSYS release on GitHub.
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File release.ps1              # 2.0.0 -> 2.0.1
    powershell -ExecutionPolicy Bypass -File release.ps1 -Bump minor  # 2.0.1 -> 2.1.0
    powershell -ExecutionPolicy Bypass -File release.ps1 -DryRun      # everything up to the commit
#>
param(
    [ValidateSet('patch', 'minor', 'major')] [string] $Bump = 'patch',
    [string] $Notes,   # Markdown file with the release text; default: list of changes from GitHub
    [switch] $DryRun
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:PATH += ";$env:USERPROFILE\.cargo\bin"

function Invoke-Step([string] $Name, [scriptblock] $Command) {
    Write-Host "== $Name" -ForegroundColor Cyan
    $global:LASTEXITCODE = 0
    # Programs write progress to stderr, which must not count as an error.
    $ErrorActionPreference = 'Continue'
    & $Command | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "$Name failed (exit code $LASTEXITCODE)" }
}

function Set-Version([string] $File, [string] $Pattern, [string] $Version) {
    $text = [IO.File]::ReadAllText($File)
    $regex = [regex] $Pattern
    if ($regex.Matches($text).Count -ne 1) { throw "Version not found in $File" }
    [IO.File]::WriteAllText($File, $regex.Replace($text, "`${1}$Version`${2}"))
}

if ($Notes) { $Notes = (Resolve-Path $Notes).Path }
if (git status --porcelain) { throw 'There are uncommitted changes. Commit them first.' }
if ((git branch --show-current) -ne 'main') { throw 'Releases are made from the main branch.' }
Invoke-Step 'GitHub login' { gh auth status }
Invoke-Step 'Fetch' { git fetch --quiet --tags origin }
if ([int](git rev-list --count HEAD..origin/main)) { throw 'origin/main has newer commits. Pull them first.' }

$toml = Join-Path $PSScriptRoot 'rust\Cargo.toml'
$lock = Join-Path $PSScriptRoot 'rust\Cargo.lock'
if ([IO.File]::ReadAllText($toml) -notmatch '(?m)^version = "(\d+)\.(\d+)\.(\d+)"') { throw 'No version in Cargo.toml' }
$major, $minor, $patch = [int] $Matches[1], [int] $Matches[2], [int] $Matches[3]
switch ($Bump) {
    'major' { $major++; $minor = 0; $patch = 0 }
    'minor' { $minor++; $patch = 0 }
    'patch' { $patch++ }
}
$version = "$major.$minor.$patch"
$tag = "v$version"
if (git tag --list $tag) { throw "Tag $tag already exists." }
Write-Host "Releasing $tag"

$committed = $false
try {
    Set-Version $toml '(?m)^(version = ")\d+\.\d+\.\d+(")' $version
    Set-Version $lock '(name = "winspeedsys"\r?\nversion = ")[\d.]+(")' $version

    Push-Location rust
    try {
        Invoke-Step 'Format check' { cargo fmt --check }
        Invoke-Step 'Clippy' { cargo clippy --release --all-targets --locked -- -D warnings }
        Invoke-Step 'Tests' { cargo test --release --locked }
        Invoke-Step 'Build' { cargo build --release --locked }
    } finally { Pop-Location }

    $dist = Join-Path $PSScriptRoot 'rust\target\dist'
    if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
    New-Item -ItemType Directory $dist | Out-Null
    Copy-Item 'rust\target\release\WinSpeedSYS.exe' $dist
    # Names without a version keep the releases/latest/download links working.
    Compress-Archive -DestinationPath "$dist\WinSpeedSYS-x64.zip" -Path "$dist\WinSpeedSYS.exe", 'LICENSE', 'THIRD-PARTY.txt'
    $sums = foreach ($name in 'WinSpeedSYS.exe', 'WinSpeedSYS-x64.zip') {
        "$((Get-FileHash "$dist\$name" -Algorithm SHA256).Hash.ToLower())  $name"
    }
    [IO.File]::WriteAllText("$dist\SHA256SUMS.txt", ($sums -join "`n") + "`n")
    $sums

    if ($DryRun) { Write-Host "Dry run: files are in $dist, nothing was published."; return }

    Invoke-Step 'Commit' { git commit --quiet -m "Release $version" -- rust/Cargo.toml rust/Cargo.lock }
    $committed = $true
} finally {
    if (-not $committed) { git checkout --quiet HEAD -- rust/Cargo.toml rust/Cargo.lock }
}

Invoke-Step 'Tag' { git tag -a $tag -m "WinSpeedSYS $version" }
Invoke-Step 'Push' { git push --quiet --atomic origin main $tag }
$text = if ($Notes) { '--notes-file', $Notes } else { , '--generate-notes' }
Invoke-Step 'GitHub release' {
    gh release create $tag "$dist\WinSpeedSYS.exe" "$dist\WinSpeedSYS-x64.zip" "$dist\SHA256SUMS.txt" --title "WinSpeedSYS $version" --verify-tag @text
}
