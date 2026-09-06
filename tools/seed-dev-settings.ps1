# Создаёт settings.json профиля (dev по умолчанию) с путями к 8 манифестам из handoff/examples/.
# Иначе Обзор на шаге 1 пуст: список модулей берётся только из settings.manifest_paths (§3.2 архитектуры).
param([ValidateSet('dev', 'release')][string]$Profile = 'dev', [switch]$Force)

$dirName = if ($Profile -eq 'dev') { 'ProjectsControl-dev' } else { 'ProjectsControl' }
$dir = Join-Path $env:APPDATA $dirName
New-Item -ItemType Directory -Force $dir | Out-Null
$file = Join-Path $dir 'settings.json'
if ((Test-Path $file) -and -not $Force) {
  Write-Output "уже есть: $file (перезапись: -Force)"
  exit 0
}
$examples = Resolve-Path (Join-Path $PSScriptRoot '..\handoff\examples')
$paths = @(Get-ChildItem $examples -Directory | ForEach-Object { Join-Path $_.FullName 'pc-module.json' } | Where-Object { Test-Path $_ })
$settings = [ordered]@{
  schema         = 1
  toasts         = [ordered]@{ enabled = $true; err = $true; guard = $true; warn = $false; biz = $false; quiet_hours = $true; sound = $false }
  poll           = [ordered]@{ status_sec = 30; log_sec = 60; data_sec = 300 }
  general        = [ordered]@{ minimize_to_tray = $true }
  manifest_paths = $paths
  features       = [ordered]@{ tickets = [ordered]@{ claude_shortcut = ''; claude_window_title = 'Claude'; claude_process = 'claude.exe'; claude_cli = '' } }
}
$json = $settings | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($file, $json, (New-Object System.Text.UTF8Encoding $false))
Write-Output "записано: $file ($($paths.Count) манифестов)"
