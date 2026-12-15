<#
.SYNOPSIS
  Безопасная локальная сборка и установка Projects control.

.DESCRIPTION
  1. Проверяет, что не активен Игровой режим (`game-mode-session.json`).
  2. При необходимости собирает release и NSIS-инсталлятор (`npm run tauri:build`).
  3. Аккуратно останавливает запущенный установленный экземпляр из `%LOCALAPPDATA%\Projects control`.
  4. Ставит новую сборку через NSIS (`/S`) и убирает лишние `.bak-*` файлы.
  5. Запускает установленное приложение обратно с `--autostart`.
#>
[CmdletBinding()]
param(
  [switch]$SkipBuild,
  [switch]$SkipTests,
  [switch]$NoStart
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$stateDir = Join-Path $env:APPDATA 'ProjectsControl'
$installDir = Join-Path $env:LOCALAPPDATA 'Projects control'
$installedExe = Join-Path $installDir 'projects-control.exe'
$sessionFile = Join-Path $stateDir 'game-mode-session.json'

if (Test-Path $sessionFile) {
  throw "Обнаружен активный или невосстановленный сеанс игрового режима ($sessionFile). Сначала выключите игровой режим."
}

Push-Location $root
try {
  $pkg = Get-Content (Join-Path $root 'package.json') -Raw | ConvertFrom-Json
  $version = $pkg.version

  if (-not $SkipTests) {
    Write-Host "==> Проверка типов и тестов (TS + Rust)..." -ForegroundColor Cyan
    npm run typecheck
    if ($LASTEXITCODE -ne 0) { throw "tsc --noEmit failed" }
    npm test
    if ($LASTEXITCODE -ne 0) { throw "vitest failed" }
    Push-Location (Join-Path $root 'src-tauri')
    try {
      cargo test --workspace
      if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }
    } finally {
      Pop-Location
    }
  }

  if (-not $SkipBuild) {
    Write-Host "==> Сборка release v$version..." -ForegroundColor Cyan
    npm run tauri:build
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }
  }

  $nsisDir = Join-Path $root 'src-tauri\target\release\bundle\nsis'
  $setup = Get-ChildItem $nsisDir -Filter "Projects control_${version}_*_x64-setup.exe" -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $setup) {
    $setup = Get-ChildItem $nsisDir -Filter "Projects control_${version}_x64-setup.exe" -ErrorAction SilentlyContinue |
      Sort-Object LastWriteTime -Descending | Select-Object -First 1
  }
  if (-not $setup) {
    throw "Не найден установщик v$version в $nsisDir"
  }

  $running = Get-Process -Name 'projects-control' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $installedExe }
  if ($running) {
    Write-Host "==> Остановка запущенного Projects control (PID $($running.Id -join ', '))..." -ForegroundColor Cyan
    $running | Stop-Process -ErrorAction SilentlyContinue
    $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 600
  }

  Write-Host "==> Тихая установка $($setup.Name)..." -ForegroundColor Cyan
  $proc = Start-Process -FilePath $setup.FullName -ArgumentList '/S' -Wait -PassThru
  if ($proc.ExitCode -ne 0) {
    throw "Установщик завершился с кодом $($proc.ExitCode)"
  }

  # Убираем накопившиеся ручные резервные копии exe (оставляем установку чистой).
  $baks = Get-ChildItem $installDir -Filter 'projects-control.exe.bak-*' -ErrorAction SilentlyContinue
  if ($baks) {
    Write-Host "==> Очистка устаревших резервных копий ($($baks.Count) шт.)..." -ForegroundColor Cyan
    $baks | Remove-Item -Force -ErrorAction SilentlyContinue
  }

  if (-not $NoStart -and (Test-Path $installedExe)) {
    Write-Host "==> Запуск Projects control v$version (--autostart)..." -ForegroundColor Cyan
    Start-Process -FilePath $installedExe -ArgumentList '--autostart'
    Start-Sleep -Seconds 2
    $started = Get-Process -Name 'projects-control' -ErrorAction SilentlyContinue |
      Where-Object { $_.Path -eq $installedExe }
    if ($started) {
      Write-Host "Готово: Projects control v$version запущен (PID $($started.Id -join ', '))." -ForegroundColor Green
    } else {
      Write-Warning "Процесс не найден через 2 с — проверьте журнал %APPDATA%\ProjectsControl\logs\"
    }
  }
} finally {
  Pop-Location
}
