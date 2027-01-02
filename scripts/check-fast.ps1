# 変更領域に応じて最小限の検査だけを高速に走らせる（Windows用。macOSでは check-fast を使う）。
# Windows PowerShell 5.1 で日本語を正しく読めるよう、このファイルはBOM付きのUTF-8で保存する。
#Requires -Version 5.1

[CmdletBinding()]
param(
    [switch]$DryRun,
    [string]$Base = '',
    [ValidateSet('', 'all', 'rust', 'fe')]
    [string]$Scope = ''
)

Set-Location (Join-Path $PSScriptRoot '..') -ErrorAction Stop

if (-not (Get-Command 'node' -ErrorAction SilentlyContinue)) {
    Write-Host '失敗しました：node が見つかりません'
    exit 1
}

$nodeArgs = @('scripts/check-fast.mjs')
if ($DryRun) {
    $nodeArgs += '--dry-run'
}
if ($Base -ne '') {
    $nodeArgs += @('--base', $Base)
}
if ($Scope -ne '') {
    $nodeArgs += @('--scope', $Scope)
}

& node @nodeArgs
exit $LASTEXITCODE
