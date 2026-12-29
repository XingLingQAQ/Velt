#requires -Version 7.0
<#
.SYNOPSIS
  Builds each Velt edition into its own dist folder.

.DESCRIPTION
  Velt ships as "one core + theme directories + Cargo feature gating":
    * Velt (single theme)  -> dist/velt-<theme>/velt.exe   (--no-default-features --features theme-<theme>)
    * Velt+ (flagship)     -> dist/velt-plus/velt.exe (--features plus; embedded VeltService)

  Each edition uses its own target directory (target/theme-<theme>, target/velt-plus)
  so feature unification never leaks a theme into a single-theme build.

.PARAMETER Theme
  Theme names to build individually. Default: paper, fluent, neutral.

.PARAMETER All
  Build every single theme listed in $KnownThemes plus Velt+.

.PARAMETER Plus
  Build Velt+ only (all themes + theme switcher + all Plus capabilities).

.PARAMETER Check
  Run `cargo check` instead of a release build.

.PARAMETER Debug
  Build the debug profile instead of release (output still lands in dist/).

.EXAMPLE
  ./scripts/build-themes.ps1
  Builds dist/velt-paper, dist/velt-fluent and dist/velt-plus.

.EXAMPLE
  ./scripts/build-themes.ps1 -Theme fluent -Check
  Only type-checks the Fluent single-theme edition.
#>
param(
    [string[]]$Theme = @(),
    [switch]$All,
    [switch]$Plus,
    [switch]$Check,
    [switch]$Debug
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repoRoot = Split-Path -Parent $PSScriptRoot
$distRoot = Join-Path $repoRoot 'dist'
$knownThemes = @('paper', 'fluent', 'neutral')

# Never touch the untracked `promo/` folder or its promo builds in `dist/promo*`.
function Assert-SafeDistPath([string]$path) {
    $full = [System.IO.Path]::GetFullPath($path)
    $distFull = [System.IO.Path]::GetFullPath($distRoot)
    if (-not $full.StartsWith($distFull, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to write outside dist/: $full"
    }
    $leaf = Split-Path -Leaf $full
    if ($leaf -like 'promo*') {
        throw "Refusing to touch promo output: $full"
    }
}

function Invoke-Edition {
    param(
        [string]$Name,
        [string]$CliArgs,
        [string]$TargetDir,
        [string]$OutDir
    )
    Assert-SafeDistPath $OutDir
    Write-Host "==> $Name  ($CliArgs)" -ForegroundColor Cyan
    $argList = @('build', '-p', 'velt-app', '--bin', 'velt', '--target-dir', $TargetDir)
    if ($Check) {
        $argList[0] = 'check'
    } elseif (-not $Debug) {
        $argList += '--release'
    }
    $argList += $CliArgs.Split(' ', [System.StringSplitOptions]::RemoveEmptyEntries)

    & cargo @argList
    if ($LASTEXITCODE -ne 0) {
        throw "Build failed for $Name (exit $LASTEXITCODE)"
    }
    if ($Check) { return }

    $profile = if ($Debug) { 'debug' } else { 'release' }
    $exe = Join-Path $TargetDir "$profile/velt.exe"
    if (-not (Test-Path -LiteralPath $exe)) {
        throw "Expected binary not found: $exe"
    }
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $OutDir 'velt.exe') -Force
    Write-Host "    -> $(Join-Path $OutDir 'velt.exe')" -ForegroundColor DarkGray
}

$singleThemes = @()
if ($All) {
    $singleThemes = $knownThemes
} elseif ($Theme.Count -gt 0) {
    $singleThemes = $Theme
} elseif (-not $Plus) {
    $singleThemes = $knownThemes
}

foreach ($name in $singleThemes) {
    if ($knownThemes -notcontains $name) {
        throw "Unknown theme '$name'. Known themes: $($knownThemes -join ', ')"
    }
    $feature = "theme-$name"
    Invoke-Edition `
        -Name "velt-$name" `
        -CliArgs "--no-default-features --features $feature" `
        -TargetDir (Join-Path $repoRoot "target/$feature") `
        -OutDir (Join-Path $distRoot "velt-$name")
}

if ($All -or $Plus) {
    $plusTarget = Join-Path $repoRoot 'target/velt-plus'
    $plusOut = Join-Path $distRoot 'velt-plus'
    Invoke-Edition `
        -Name 'velt-plus' `
        -CliArgs '--features plus' `
        -TargetDir $plusTarget `
        -OutDir $plusOut
}

Write-Host 'Done.' -ForegroundColor Green