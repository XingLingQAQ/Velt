param([switch] $PreviewOnly)
$ErrorActionPreference = 'Stop'
$runtime = Join-Path $HOME '.cache\codex-runtimes\codex-primary-runtime\dependencies'
$media = Join-Path $HOME 'scoop\persist\nodejs\bin\node_modules\@motionharness\cli\node_modules\@motionharness\media-win32-x64\media'
$python = 'python'
if (Test-Path -LiteralPath "$runtime\python\python.exe") {
    $python = "$runtime\python\python.exe"
    $env:NODE_PATH = "$runtime\node\node_modules;$env:NODE_PATH"
}
if (Test-Path -LiteralPath "$PSScriptRoot\..\target\film\audio\scipy") {
    $env:PYTHONPATH = "$PSScriptRoot\..\target\film\audio;$env:PYTHONPATH"
}
if (!$env:FFMPEG -and (Test-Path -LiteralPath "$media\ffmpeg.exe")) {
    $env:FFMPEG = "$media\ffmpeg.exe"
}
node "$PSScriptRoot\footage.cjs"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
node "$PSScriptRoot\film.cjs" preview
if ($LASTEXITCODE) { exit $LASTEXITCODE }
if (!$PreviewOnly) {
    & $python "$PSScriptRoot\score.py"
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    node "$PSScriptRoot\film.cjs" render
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
