# Rustとフロントエンドの検査をすべて走らせる（Windows用。macOSでは check-all を使う）。
# 1つでも失敗したら、そこで止まり、0以外の終了コードを返す。
# Windows PowerShell 5.1 で日本語を正しく読めるよう、このファイルはBOM付きのUTF-8で保存する。
#Requires -Version 5.1

# $ErrorActionPreference = 'Stop' は使わない。Windows PowerShell 5.1 では、
# 標準エラーをリダイレクトしたときにcargoの進捗表示まで失敗として扱われるため。
# 成否は各コマンドの終了コードで判定する。
Set-Location (Join-Path $PSScriptRoot '..') -ErrorAction Stop

$totalSw = [System.Diagnostics.Stopwatch]::StartNew()

function Invoke-Step {
    param(
        [string]$Name,
        [string]$Command,
        [string[]]$Arguments
    )
    Write-Host ''
    Write-Host "==> ${Name}"
    if (-not (Get-Command $Command -ErrorAction SilentlyContinue)) {
        Write-Host "失敗しました：${Name}（${Command} が見つかりません）"
        exit 1
    }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    & $Command @Arguments
    $sw.Stop()
    if ($LASTEXITCODE -ne 0) {
        Write-Host "失敗しました：${Name}（終了コード ${LASTEXITCODE}・$([math]::Round($sw.Elapsed.TotalSeconds, 1))s）"
        exit $LASTEXITCODE
    }
    Write-Host "    完了（$([math]::Round($sw.Elapsed.TotalSeconds, 1))s）"
}

Invoke-Step '構造ラチェットゲート（arch-check）' 'node' @('scripts/arch-check.mjs')
Invoke-Step 'スクリプト自己テスト（scripts/test）' 'node' @('--test', 'scripts/test/*.test.mjs')
Invoke-Step 'Rust：書式（cargo fmt --check）' 'cargo' @('fmt', '--all', '--', '--check')
Invoke-Step 'Rust：静的検査（clippy）' 'cargo' @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings')
Invoke-Step 'Rust：静的検査（ts-export フィーチャ）' 'cargo' @('clippy', '-p', 'scn-lang', '-p', 'scn-workspace', '-p', 'scn-ai', '-p', 'scn-app-core', '--features', 'ts-export', '--all-targets', '--', '-D', 'warnings')
Invoke-Step 'クレート推移依存検査（check-deps）' 'node' @('scripts/check-deps.mjs')
# doctest はワークスペースに 0 件のため対象外にして実行時間を抑える。
Invoke-Step 'Rust：テスト（失敗しても残りのテストを走らせ、まとめて通知する）' 'cargo' @('test', '--workspace', '--lib', '--bins', '--tests', '--no-fail-fast')
Invoke-Step 'pnpm：依存の導入（lockfileは変えない）' 'pnpm' @('install', '--frozen-lockfile')
Invoke-Step 'IPC 生成型＆契約フィクスチャ整合（gen-ipc-types --check）' 'node' @('scripts/gen-ipc-types.mjs', '--check')
Invoke-Step 'フロント：書式と静的検査（Biome）' 'pnpm' @('run', 'lint')
Invoke-Step 'フロント：型検査（typecheck のあるパッケージ）' 'pnpm' @('run', 'typecheck')
Invoke-Step 'フロント：テスト（test のあるパッケージ）' 'pnpm' @('run', 'test')
Invoke-Step '越境検証：scn_dst_harness ビルド（Rust↔TS 実コード結合）' 'cargo' @('build', '-p', 'scn-app-core', '--bin', 'scn_dst_harness')
Invoke-Step '越境検証：Rust↔TS インターリーブテスト（test:dst）' 'pnpm' @('-C', 'app', 'run', 'test:dst')

$totalSw.Stop()
Write-Host ''
Write-Host "すべての検査に成功しました（合計 $([math]::Round($totalSw.Elapsed.TotalSeconds, 1))s）。"
