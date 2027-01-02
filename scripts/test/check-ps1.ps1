# Windows PowerShell 5.1 向けスクリプト（check-all.ps1 / check-fast.ps1）の構文・BOM・引数検証（T8-01 / D107）。
# Windows PowerShell 5.1 で日本語を正しく読めるよう、このファイルはBOM付きのUTF-8で保存する。
#Requires -Version 5.1

$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..\..')

$psFiles = @(
    'scripts\check-all.ps1',
    'scripts\check-fast.ps1',
    'scripts\test\check-ps1.ps1'
)

foreach ($f in $psFiles) {
    $resolved = (Resolve-Path $f).Path
    $bytes = [System.IO.File]::ReadAllBytes($resolved)
    if ($bytes.Length -lt 3 -or $bytes[0] -ne 0xEF -or $bytes[1] -ne 0xBB -or $bytes[2] -ne 0xBF) {
        throw "${f}: UTF-8 BOM missing"
    }
    $tokens = $null
    $errs = $null
    [System.Management.Automation.Language.Parser]::ParseFile($resolved, [ref]$tokens, [ref]$errs) | Out-Null
    if ($errs.Count -gt 0) {
        throw "${f}: PowerShell syntax error: $($errs | Out-String)"
    }
}

& powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check-fast.ps1 -DryRun
if ($LASTEXITCODE -ne 0) {
    throw "check-fast.ps1 -DryRun failed with exit code $LASTEXITCODE"
}

& powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check-fast.ps1 -Scope fe -DryRun
if ($LASTEXITCODE -ne 0) {
    throw "check-fast.ps1 -Scope fe -DryRun failed with exit code $LASTEXITCODE"
}

# 不正な -Scope 指定が ValidateSet により非ゼロで拒否されることを確認する。
& powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check-fast.ps1 -Scope invalid_scope -DryRun *> $null
if ($LASTEXITCODE -eq 0) {
    throw "check-fast.ps1 accepted invalid -Scope"
}

Write-Host 'PowerShell 5.1 script validation OK.'
