# Smoke-проверка release-бинаря строго в dev-профиле (PC_PROFILE=dev):
# 1) Запускает projects-control.exe --autostart в dev-профиле (не трогает Release и %APPDATA%\ProjectsControl).
# 2) Проверяет, что процесс стабильно запущен и НЕ породил дочерних процессов WebView2 (ленивый трей).
# 3) Проверяет запись startup.lazy_tray_only в логе dev-профиля и корректно останавливает процесс.
param(
  [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\projects-control.exe'),
  [int]$WaitSec = 5
)

$ErrorActionPreference = 'Stop'
$ExePath = (Resolve-Path $Exe).Path

function Get-Tree($rootPid) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine
  $byParent = @{}
  foreach ($p in $all) {
    if (-not $byParent.ContainsKey($p.ParentProcessId)) { $byParent[$p.ParentProcessId] = @() }
    $byParent[$p.ParentProcessId] += $p
  }
  $result = @(); $stack = @($all | Where-Object { $_.ProcessId -eq $rootPid })
  while ($stack.Count) {
    $cur = $stack[0]
    $stack = if ($stack.Count -gt 1) { $stack[1..($stack.Count - 1)] } else { @() }
    if ($null -eq $cur) { continue }
    $result += $cur
    if ($byParent.ContainsKey($cur.ProcessId)) { $stack += $byParent[$cur.ProcessId] }
  }
  return $result
}

$prevProfile = $env:PC_PROFILE
$env:PC_PROFILE = 'dev'
$proc = $null
try {
  $proc = Start-Process -FilePath $ExePath -ArgumentList '--autostart' -PassThru
  Start-Sleep -Seconds $WaitSec

  if ($proc.HasExited) {
    throw "Dev-процесс завершился раньше времени с кодом $($proc.ExitCode)"
  }

  $tree = @(Get-Tree $proc.Id)
  $webviews = @($tree | Where-Object { $_.Name -match 'msedgewebview2' })
  $rustMb = [math]::Round(((Get-Process -Id $proc.Id).WorkingSet64 / 1MB), 1)

  Write-Output ("PID={0}  rust_ws={1} MB  tree_procs={2}  webview_procs={3}" -f $proc.Id, $rustMb, $tree.Count, $webviews.Count)
  if ($webviews.Count -gt 0) {
    throw "Ожидали 0 процессов WebView2 при --autostart, найдено $($webviews.Count)"
  }

  $logDir = Join-Path $env:APPDATA 'ProjectsControl-dev\logs'
  $latestLog = Get-ChildItem -LiteralPath $logDir -Filter 'app.*.log' -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if ($latestLog) {
    $tail = (Get-Content -LiteralPath $latestLog.FullName -Tail 40) -join "`n"
    if ($tail -match 'startup\.lazy_tray_only') {
      Write-Output "Log check OK: startup.lazy_tray_only in $($latestLog.Name)"
    } else {
      Write-Warning "В хвосте $($latestLog.Name) не найден маркер startup.lazy_tray_only (возможно, выгрузка WebView отключена в dev settings.json)"
    }
  }
} finally {
  if ($proc -and -not $proc.HasExited) {
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
    $proc.WaitForExit(5000) | Out-Null
  }
  if ($null -eq $prevProfile) {
    Remove-Item Env:PC_PROFILE -ErrorAction SilentlyContinue
  } else {
    $env:PC_PROFILE = $prevProfile
  }
}

Write-Output 'smoke-dev OK'
