# Q6 (§1): CPU в трее — среднее по дереву процессов за окно (сумма, нормировано на число ядер).
# Метод: два замера TotalProcessorTime по дереву с интервалом, delta / (ядра * окно).
param([string]$UserData = 'ProjectsControl', [int]$WindowSec = 60)

function Get-TreePids($rootPid) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
  $byParent = @{}
  foreach ($p in $all) {
    if (-not $byParent.ContainsKey($p.ParentProcessId)) { $byParent[$p.ParentProcessId] = @() }
    $byParent[$p.ParentProcessId] += $p.ProcessId
  }
  $pids = @(); $stack = @($rootPid)
  while ($stack.Count) {
    $cur = $stack[0]; $stack = if ($stack.Count -gt 1) { $stack[1..($stack.Count - 1)] } else { @() }
    $pids += $cur
    if ($byParent.ContainsKey($cur)) { $stack += $byParent[$cur] }
  }
  return $pids
}

$root = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'projects-control.exe' -and $_.CommandLine -match [regex]::Escape($UserData) } | Select-Object -First 1
if (-not $root) { $root = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'projects-control.exe' } | Select-Object -First 1 }
if (-not $root) { Write-Error "projects-control.exe не найден"; exit 1 }
$cores = (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors

function Sum-CpuMs($pids) {
  $sum = 0.0
  foreach ($id in $pids) {
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($p) { $sum += $p.TotalProcessorTime.TotalMilliseconds }
  }
  return $sum
}

$pids = Get-TreePids $root.ProcessId
$t0 = Sum-CpuMs $pids
Start-Sleep -Seconds $WindowSec
$pids = Get-TreePids $root.ProcessId
$t1 = Sum-CpuMs $pids
$busyMs = $t1 - $t0
$pct = [math]::Round(100.0 * $busyMs / ($cores * $WindowSec * 1000.0), 3)
Write-Output ("CPU (сумма по дереву, {0} ядер, окно {1} с): {2} %  [{3} мс занято]" -f $cores, $WindowSec, $pct, [math]::Round($busyMs))
