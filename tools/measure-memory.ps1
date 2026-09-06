# Q5 (§1): память по транзитивному дереву процессов от нашего PID.
# Наш корень: projects-control.exe, чья командная строка содержит наш userDataFolder (ProjectsControl[-dev]).
# Вывод: total + разбивка rust / webview и по --type (renderer/gpu-process/utility).
param([string]$UserData = 'ProjectsControl', [int]$IntervalSec = 0, [int]$Count = 1)

function Get-Tree($rootPid) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine
  $byParent = @{}
  foreach ($p in $all) {
    if (-not $byParent.ContainsKey($p.ParentProcessId)) { $byParent[$p.ParentProcessId] = @() }
    $byParent[$p.ParentProcessId] += $p
  }
  $result = @(); $stack = @($all | Where-Object { $_.ProcessId -eq $rootPid })
  while ($stack.Count) {
    $cur = $stack[0]; $stack = $stack[1..($stack.Count)]
    if ($null -eq $cur) { continue }
    $result += $cur
    if ($byParent.ContainsKey($cur.ProcessId)) { $stack += $byParent[$cur.ProcessId] }
  }
  return $result
}

$root = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'projects-control.exe' -and $_.CommandLine -match [regex]::Escape($UserData) } | Select-Object -First 1
if (-not $root) { $root = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'projects-control.exe' } | Select-Object -First 1 }
if (-not $root) { Write-Error "projects-control.exe не найден"; exit 1 }

for ($iter = 0; $iter -lt $Count; $iter++) {
  $tree = Get-Tree $root.ProcessId
  $rust = 0; $webview = 0; $byType = @{ renderer = 0; 'gpu-process' = 0; utility = 0; other = 0 }
  foreach ($p in $tree) {
    $ws = (Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue).WorkingSet64
    if (-not $ws) { continue }
    if ($p.Name -eq 'projects-control.exe') { $rust += $ws }
    else {
      $webview += $ws
      if ($p.CommandLine -match '--type=([a-z-]+)') {
        $t = $Matches[1]; if ($byType.ContainsKey($t)) { $byType[$t] += $ws } else { $byType['other'] += $ws }
      } else { $byType['other'] += $ws }
    }
  }
  $mb = { param($b) [math]::Round($b / 1MB, 1) }
  $ts = (Get-Date).ToString('HH:mm:ss')
  Write-Output ("{0}  total={1} MB  rust={2} MB  webview={3} MB  (renderer={4} gpu={5} utility={6} other={7})  procs={8}" -f `
    $ts, (& $mb ($rust + $webview)), (& $mb $rust), (& $mb $webview), (& $mb $byType.renderer), (& $mb $byType.'gpu-process'), (& $mb $byType.utility), (& $mb $byType.other), $tree.Count)
  if ($IntervalSec -gt 0 -and $iter -lt $Count - 1) { Start-Sleep -Seconds $IntervalSec }
}
