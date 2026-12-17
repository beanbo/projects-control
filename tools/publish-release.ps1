<#
.SYNOPSIS
  Сборка и публикация релиза Projects control на GitHub Releases (с SHA-256).

.DESCRIPTION
  1. Проверяет совпадение версий в package.json, src-tauri/tauri.conf.json и src-tauri/Cargo.toml.
  2. Прогоняет gen:ipc, typecheck, vitest и cargo test --workspace (если не указан -SkipTests).
  3. Собирает release + NSIS-инсталлятор (если не указан -SkipBuild).
  4. Упаковывает ProjectsControl-Setup-<ver>-x64.exe и ProjectsControl-Setup-<ver>-x64.exe.sha256
     в dist-release\v<ver>\ (этот формат проверяет встроенный апдейтер).
  5. Создаёт/проверяет тег v<ver>, пушит main + тег в origin и публикует релиз через gh CLI.
#>
[CmdletBinding()]
param(
  [switch]$SkipTests,
  [switch]$SkipBuild,
  [switch]$Draft,
  [switch]$AllowDirty,
  [string]$NotesFile
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Read-ChangelogSection([string]$Path, [string]$Version) {
  if (-not (Test-Path -LiteralPath $Path)) { return $null }
  $lines = Get-Content -LiteralPath $Path -Encoding UTF8
  $capturing = $false
  $buf = New-Object System.Collections.Generic.List[string]
  foreach ($line in $lines) {
    if ($line -match "^##\s+v?$([regex]::Escape($Version))\b") {
      $capturing = $true
      continue
    }
    if ($capturing -and $line -match '^##\s+') {
      break
    }
    if ($capturing) {
      $buf.Add($line)
    }
  }
  $text = ($buf -join "`n").Trim()
  if ([string]::IsNullOrWhiteSpace($text)) { return $null }
  return $text
}

Push-Location $root
try {
  $pkg = Get-Content (Join-Path $root 'package.json') -Raw | ConvertFrom-Json
  $tauri = Get-Content (Join-Path $root 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
  $cargo = Get-Content (Join-Path $root 'src-tauri\Cargo.toml') -Raw
  $cargoVer = [regex]::Match($cargo, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value

  $version = $pkg.version
  if ($tauri.version -ne $version -or $cargoVer -ne $version) {
    throw "Версии расходятся: package.json=$version, tauri.conf.json=$($tauri.version), Cargo.toml=$cargoVer"
  }
  $tag = "v$version"
  Write-Host "==> Подготовка релиза Projects control $tag" -ForegroundColor Cyan

  if (-not $AllowDirty) {
    $dirty = git status --porcelain
    if ($dirty) {
      throw "В рабочем дереве есть незакоммиченные изменения. Закоммитьте их или передайте -AllowDirty."
    }
  }

  $remote = git remote get-url origin 2>$null
  if (-not $remote) {
    throw "Не настроен git remote 'origin'."
  }

  if (-not $SkipTests) {
    Write-Host "==> Проверка IPC, типов и тестов (TS + Rust)..." -ForegroundColor Cyan
    npm run gen:ipc
    if ($LASTEXITCODE -ne 0) { throw "gen:ipc failed" }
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
    Write-Host "==> Сборка release $tag..." -ForegroundColor Cyan
    npm run tauri:build
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }
  }

  $nsisDir = Join-Path $root 'src-tauri\target\release\bundle\nsis'
  $setupSrc = Get-ChildItem $nsisDir -Filter "Projects control_${version}_x64-setup.exe" -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $setupSrc) {
    $setupSrc = Get-ChildItem $nsisDir -Filter "Projects control_${version}_*_x64-setup.exe" -ErrorAction SilentlyContinue |
      Sort-Object LastWriteTime -Descending | Select-Object -First 1
  }
  if (-not $setupSrc) {
    throw "Не найден NSIS-инсталлятор $version в $nsisDir"
  }

  $outDir = Join-Path $root "dist-release\$tag"
  New-Item -ItemType Directory -Force $outDir | Out-Null
  $assetName = "ProjectsControl-Setup-$version-x64.exe"
  $assetPath = Join-Path $outDir $assetName
  $shaPath = "$assetPath.sha256"

  Copy-Item -LiteralPath $setupSrc.FullName -Destination $assetPath -Force
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try {
    $fs = [System.IO.File]::OpenRead($assetPath)
    try {
      $hash = ([System.BitConverter]::ToString($sha.ComputeHash($fs)) -replace '-', '').ToLowerInvariant()
    } finally {
      $fs.Dispose()
    }
  } finally {
    $sha.Dispose()
  }
  [System.IO.File]::WriteAllText($shaPath, "$hash  $assetName`n", [System.Text.Encoding]::ASCII)
  Write-Host "==> Артефакт: $assetName ($((Get-Item $assetPath).Length) Б)" -ForegroundColor Cyan
  Write-Host "    SHA-256:  $hash" -ForegroundColor DarkGray

  # Подготовка release notes (CHANGELOG.md + SHA-256 хвост).
  $notesPath = Join-Path $outDir 'release-notes.md'
  if ($NotesFile -and (Test-Path -LiteralPath $NotesFile)) {
    Copy-Item -LiteralPath $NotesFile -Destination $notesPath -Force
  } else {
    $section = Read-ChangelogSection (Join-Path $root 'CHANGELOG.md') $version
    if (-not $section) {
      $section = "Релиз Projects control $tag."
    }
    $fullNotes = @"
$section

## Установка и SHA-256
- Установщик Windows (x64, без прав администратора): ``$assetName``
- SHA-256: ``$hash``
"@
    [System.IO.File]::WriteAllText($notesPath, $fullNotes, [System.Text.UTF8Encoding]::new($false))
  }

  # Тег и push.
  $headSha = (git rev-parse HEAD).Trim()
  $hasTag = ((git tag -l $tag) -join '').Trim()
  if ($hasTag) {
    $tagSha = (git rev-list -n 1 $tag).Trim()
    if ($tagSha -ne $headSha) {
      Write-Host "==> Обновление локального тега $tag на HEAD ($headSha)..." -ForegroundColor Yellow
      git tag -f -a $tag -m "Projects control $tag"
    }
  } else {
    git tag -a $tag -m "Projects control $tag"
  }

  Write-Host "==> Отправка main и тега $tag в origin..." -ForegroundColor Cyan
  git push origin main
  if ($LASTEXITCODE -ne 0) { throw "git push main failed" }
  git push origin $tag --force
  if ($LASTEXITCODE -ne 0) { throw "git push tag failed" }

  # Публикация или обновление GitHub Release.
  $exists = $false
  $prevEap = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try {
    $null = & gh release view $tag 2>&1
    if ($LASTEXITCODE -eq 0) { $exists = $true }
  } finally {
    $ErrorActionPreference = $prevEap
  }

  if ($exists) {
    Write-Host "==> Обновление существующего GitHub Release $tag..." -ForegroundColor Cyan
    gh release upload $tag $assetPath $shaPath --clobber
    if ($LASTEXITCODE -ne 0) { throw "gh release upload failed" }
    gh release edit $tag --title "Projects control $tag" --notes-file $notesPath
    if ($LASTEXITCODE -ne 0) { throw "gh release edit failed" }
  } else {
    Write-Host "==> Создание GitHub Release $tag..." -ForegroundColor Cyan
    $ghArgs = @('release', 'create', $tag, $assetPath, $shaPath, '--title', "Projects control $tag", '--notes-file', $notesPath)
    if ($Draft) { $ghArgs += '--draft' }
    & gh @ghArgs
    if ($LASTEXITCODE -ne 0) { throw "gh release create failed" }
  }

  $url = (gh release view $tag --json url -q .url).Trim()
  Write-Host "Готово: релиз $tag опубликован → $url" -ForegroundColor Green
} finally {
  Pop-Location
}
