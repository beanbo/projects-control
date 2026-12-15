$ErrorActionPreference = 'Stop'
$WarningPreference = 'SilentlyContinue'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

# ─── helpers ─────────────────────────────────────────────────────────────────

function Write-Utf8NoBom([string]$path, [string]$text) {
    $dir = [IO.Path]::GetDirectoryName($path)
    if ($dir) { [IO.Directory]::CreateDirectory($dir) | Out-Null }
    $draft = "$path.$([guid]::NewGuid()).tmp"
    try {
        [IO.File]::WriteAllText($draft, $text, [Text.UTF8Encoding]::new($false))
        if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
        [IO.File]::Move($draft, $path)
    } finally {
        if ([IO.File]::Exists($draft)) { [IO.File]::Delete($draft) }
    }
}

function Read-Utf8Json([string]$path) {
    $raw = [IO.File]::ReadAllText($path, [Text.UTF8Encoding]::new($false))
    if ($raw.Length -gt 0 -and $raw[0] -eq [char]0xFEFF) { $raw = $raw.Substring(1) }
    ConvertFrom-Json -InputObject $raw
}

function Wait-Until([scriptblock]$test, [double]$seconds, [string]$errorText) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if (& $test) { return }
        Start-Sleep -Milliseconds 400
    } while ($timer.Elapsed.TotalSeconds -lt $seconds)
    throw $errorText
}

function To-Array($v) {
    if ($null -eq $v) { return @() }
    @($v | Where-Object { $null -ne $_ })
}

function Expand-Path([string]$raw) {
    if (!$raw) { return '' }
    [Environment]::ExpandEnvironmentVariables($raw)
}

function Get-AllCimProcesses {
    @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
}

function Get-MatchingProcesses($matchSpecs, [bool]$sessionOnly = $false, $cachedProcs = $null) {
    $procs = if ($null -ne $cachedProcs) { $cachedProcs } else { Get-AllCimProcesses }
    $byId = @{}
    foreach ($spec in @($matchSpecs)) {
        if (!$spec) { continue }
        $nameFilter = if ($spec.PSObject.Properties['name'] -and $spec.name) { $spec.name.ToLowerInvariant() } else { $null }
        $cmdPattern = if ($spec.PSObject.Properties['cmdline_match'] -and $spec.cmdline_match) { $spec.cmdline_match } else { $null }
        foreach ($p in $procs) {
            if ($sessionOnly -and [int]$p.SessionId -eq 0) { continue }
            $pBase = [IO.Path]::GetFileNameWithoutExtension($p.Name).ToLowerInvariant()
            $pName = $p.Name.ToLowerInvariant()
            if ($nameFilter -and $pBase -ne $nameFilter -and $pName -ne $nameFilter) { continue }
            if ($cmdPattern) {
                $cmd = if ($p.CommandLine) { $p.CommandLine } else { '' }
                if ($cmd -notmatch $cmdPattern) { continue }
            }
            $byId[[int]$p.ProcessId] = $p
        }
    }
    @($byId.Values)
}

function Get-AppMatchingProcesses($app, $cachedProcs = $null) {
    $specs = @()
    foreach ($n in @($app.process_names)) {
        if ($n) {
            if ($app.PSObject.Properties['cmdline_match'] -and $app.cmdline_match) {
                $specs += [PSCustomObject]@{ name = $n; cmdline_match = $app.cmdline_match }
            } else {
                $specs += [PSCustomObject]@{ name = $n }
            }
        }
    }
    if ($specs.Count -eq 0 -and $app.PSObject.Properties['cmdline_match'] -and $app.cmdline_match) {
        $specs += [PSCustomObject]@{ cmdline_match = $app.cmdline_match }
    }
    if ($app.PSObject.Properties['extra_cmdline_matches'] -and $app.extra_cmdline_matches) {
        foreach ($cm in @(To-Array $app.extra_cmdline_matches)) {
            if ($cm) { $specs += [PSCustomObject]@{ cmdline_match = $cm } }
        }
    }
    $sessionOnly = [bool]($app.PSObject.Properties['session_only'] -and $app.session_only)
    Get-MatchingProcesses $specs $sessionOnly $cachedProcs
}

function Get-DescendantPids([int[]]$rootPids, $cachedProcs = $null) {
    $procs = if ($null -ne $cachedProcs) { $cachedProcs } else { Get-AllCimProcesses }
    $children = @{}
    foreach ($p in $procs) {
        $ppid = [int]$p.ParentProcessId
        if (!$children.ContainsKey($ppid)) { $children[$ppid] = New-Object System.Collections.Generic.List[int] }
        $children[$ppid].Add([int]$p.ProcessId)
    }
    $seen = New-Object 'System.Collections.Generic.HashSet[int]'
    $queue = New-Object 'System.Collections.Generic.Queue[int]'
    foreach ($rp in $rootPids) {
        if ($seen.Add($rp)) { $queue.Enqueue($rp) }
    }
    $ordered = New-Object System.Collections.Generic.List[int]
    while ($queue.Count -gt 0) {
        $cur = $queue.Dequeue()
        $ordered.Add($cur)
        if ($children.ContainsKey($cur)) {
            foreach ($ch in $children[$cur]) {
                if ($seen.Add($ch)) { $queue.Enqueue($ch) }
            }
        }
    }
    @($ordered)
}

function Stop-ProcessList([int[]]$pids, [bool]$graceful = $false, [bool]$killTree = $true, [double]$graceSec = 4.0) {
    $myPid = $PID
    $targets = @($pids | Where-Object { $_ -gt 0 -and $_ -ne $myPid } | Select-Object -Unique)
    if ($targets.Count -eq 0) { return }

    if ($graceful) {
        foreach ($id in $targets) {
            try {
                $gp = Get-Process -Id $id -ErrorAction Stop
                if ($gp.MainWindowHandle -ne [IntPtr]::Zero) {
                    $null = $gp.CloseMainWindow()
                }
            } catch { }
        }
        $sw = [Diagnostics.Stopwatch]::StartNew()
        while ($sw.Elapsed.TotalSeconds -lt $graceSec) {
            $alive = @($targets | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
            if ($alive.Count -eq 0) { break }
            Start-Sleep -Milliseconds 250
        }
    }

    $allPids = if ($killTree) {
        Get-DescendantPids $targets
    } else {
        $targets
    }
    # Останавливаем сверху вниз, чтобы родительский сторож не успел перезапустить дочерние процессы.
    foreach ($id in $allPids) {
        if ($id -le 0 -or $id -eq $myPid) { continue }
        try {
            Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
        } catch { }
    }
    # Вторая волна снизу вверх для тех, кто успел породиться за миллисекунды до смерти родителя.
    Start-Sleep -Milliseconds 200
    $rem = @($allPids | Where-Object { $_ -ne $myPid -and (Get-Process -Id $_ -ErrorAction SilentlyContinue) })
    foreach ($id in $rem) {
        try { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue } catch { }
    }
}

function Capture-AppExecutable($app, $matched) {
    $list = @(To-Array $matched)
    if ($list.Count -eq 0) { return $null }
    $preferred = if ($app.PSObject.Properties['detect_process'] -and $app.detect_process) {
        $app.detect_process.ToLowerInvariant()
    } elseif ($app.process_names -and @($app.process_names).Count -gt 0) {
        @($app.process_names)[0].ToLowerInvariant()
    } else { $null }
    if ($preferred) {
        foreach ($p in $list) {
            $b = [IO.Path]::GetFileNameWithoutExtension($p.Name).ToLowerInvariant()
            if ($b -eq $preferred -and $p.ExecutablePath) { return $p.ExecutablePath }
        }
    }
    foreach ($p in $list) {
        if ($p.ExecutablePath) { return $p.ExecutablePath }
    }
    $null
}

# ─── pause_service helpers (совместимо с game_mode.ps1) ──────────────────────

function Get-PauseTask([string]$taskPath, [string]$taskName) {
    $tp = if ($taskPath) { $taskPath } else { '\' }
    $matches = @(Get-ScheduledTask -TaskPath $tp -TaskName $taskName -ErrorAction SilentlyContinue |
        Where-Object TaskName -CEQ $taskName)
    if ($matches.Count -ne 1) { throw "Задача $taskName недоступна." }
    $matches[0]
}

function Get-PauseServiceProcess($svc) {
    $filter = "State = 2 AND LocalPort = $($svc.service_port)"
    $listeners = @(Get-CimInstance -Namespace root/StandardCimv2 -ClassName MSFT_NetTCPConnection -Filter $filter |
        Select-Object -ExpandProperty OwningProcess -Unique)
    if ($listeners.Count -eq 0) { return $null }
    if ($listeners.Count -gt 1) { throw 'Порт службы используется несколькими процессами.' }
    $ident = Get-CimInstance Win32_Process -Filter "ProcessId = $($listeners[0])"
    $pattern = '(?:^|\s)-m\s+"?{0}"?(?:\s|$)' -f [regex]::Escape($svc.service_module)
    if (!$ident -or $ident.CommandLine -notmatch $pattern) {
        throw 'Порт службы занят другим процессом.'
    }
    Get-Process -Id $ident.ProcessId -ErrorAction SilentlyContinue
}

function Invoke-PauseApi($svc, [string]$route, [string]$method) {
    $req = [Net.HttpWebRequest]::Create("http://127.0.0.1:$($svc.service_port)$route")
    $req.Proxy = $null
    $req.Method = $method
    $req.AllowAutoRedirect = $false
    $req.Timeout = 3000
    $req.ReadWriteTimeout = 3000
    if ($method -eq 'POST') {
        $req.ContentLength = 0
        if ($svc.PSObject.Properties['shutdown_header'] -and $svc.shutdown_header) {
            $req.Headers.Add($svc.shutdown_header.name, $svc.shutdown_header.value)
        }
    }
    $response = $req.GetResponse()
    try {
        $reader = [IO.StreamReader]::new($response.GetResponseStream())
        try {
            if ((ConvertFrom-Json -InputObject $reader.ReadToEnd()).ok -ne $true) {
                throw 'Служба не подтвердила запрос.'
            }
        } finally { $reader.Dispose() }
    } finally { $response.Dispose() }
}

function Set-PauseMarker([string]$pauseFile, [string]$sessionId) {
    if ([IO.File]::Exists($pauseFile)) {
        if ([IO.File]::ReadAllText($pauseFile) -ceq $sessionId) { return }
        throw 'У службы уже есть другая пауза.'
    }
    Write-Utf8NoBom $pauseFile $sessionId
}

function Release-PauseMarker([string]$pauseFile, [string]$sessionId) {
    if (![IO.File]::Exists($pauseFile)) { return }
    if ([IO.File]::ReadAllText($pauseFile) -cne $sessionId) {
        throw 'Пауза службы принадлежит другому сеансу.'
    }
    [IO.File]::Delete($pauseFile)
}

function Validate-PauseService($svc) {
    $pf = Expand-Path $svc.pause_file
    if (!$svc.task_name -or $svc.task_name -match '[*?\[\]\\]' -or
        !$svc.service_port -or $svc.service_module -notmatch '^[a-zA-Z_][a-zA-Z0-9_.]*$' -or
        $svc.health_path -notmatch '^/(?!/)[a-zA-Z0-9_./-]+$' -or
        $svc.shutdown_path -notmatch '^/(?!/)[a-zA-Z0-9_./-]+$' -or
        ![IO.Path]::IsPathRooted($pf) -or !$pf.EndsWith('.pause')) {
        throw "Недопустимые параметры службы $($svc.label)."
    }
}

# ─── elevated batch runner (единый запрос UAC для всех админ-целей) ──────────

function Invoke-ElevatedBatch([string]$subAction, $payload) {
    $tempBase = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'ProjectsControl'
    [IO.Directory]::CreateDirectory($tempBase) | Out-Null
    $tag = [guid]::NewGuid().ToString('N')
    $inFile  = Join-Path $tempBase "gm-elev-$tag.in.json"
    $outFile = Join-Path $tempBase "gm-elev-$tag.out.json"
    $psFile  = Join-Path $tempBase "gm-elev-$tag.ps1"

    $elevScript = @'
param([string]$InPath, [string]$OutPath)
$ErrorActionPreference = 'Stop'
$WarningPreference = 'SilentlyContinue'
$ProgressPreference = 'SilentlyContinue'

function Write-JsonOut($obj) {
    $json = $obj | ConvertTo-Json -Depth 8 -Compress
    [IO.File]::WriteAllText($OutPath, $json, [Text.UTF8Encoding]::new($false))
}

function Stop-ProcTree([int[]]$rootPids) {
    $procs = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
    $children = @{}
    foreach ($p in $procs) {
        $ppid = [int]$p.ParentProcessId
        if (!$children.ContainsKey($ppid)) { $children[$ppid] = New-Object System.Collections.Generic.List[int] }
        $children[$ppid].Add([int]$p.ProcessId)
    }
    $seen = New-Object 'System.Collections.Generic.HashSet[int]'
    $queue = New-Object 'System.Collections.Generic.Queue[int]'
    foreach ($rp in $rootPids) { if ($rp -gt 0 -and $seen.Add($rp)) { $queue.Enqueue($rp) } }
    $ordered = New-Object System.Collections.Generic.List[int]
    while ($queue.Count -gt 0) {
        $cur = $queue.Dequeue()
        $ordered.Add($cur)
        if ($children.ContainsKey($cur)) {
            foreach ($ch in $children[$cur]) { if ($seen.Add($ch)) { $queue.Enqueue($ch) } }
        }
    }
    foreach ($id in $ordered) {
        if ($id -gt 0 -and $id -ne $PID) {
            try { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue } catch { }
        }
    }
}

function Find-MatchedPids($specs, [bool]$sessionOnly = $false) {
    $procs = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
    $pids = New-Object System.Collections.Generic.List[int]
    foreach ($spec in @($specs)) {
        if (!$spec) { continue }
        $nf = if ($spec.PSObject.Properties['name'] -and $spec.name) { $spec.name.ToLowerInvariant() } else { $null }
        $cm = if ($spec.PSObject.Properties['cmdline_match'] -and $spec.cmdline_match) { $spec.cmdline_match } else { $null }
        foreach ($p in $procs) {
            if ($sessionOnly -and [int]$p.SessionId -eq 0) { continue }
            $b = [IO.Path]::GetFileNameWithoutExtension($p.Name).ToLowerInvariant()
            $n = $p.Name.ToLowerInvariant()
            if ($nf -and $b -ne $nf -and $n -ne $nf) { continue }
            if ($cm) {
                $cmd = if ($p.CommandLine) { $p.CommandLine } else { '' }
                if ($cmd -notmatch $cm) { continue }
            }
            $pids.Add([int]$p.ProcessId)
        }
    }
    @($pids | Select-Object -Unique)
}

try {
    $raw = [IO.File]::ReadAllText($InPath, [Text.UTF8Encoding]::new($false))
    $req = ConvertFrom-Json -InputObject $raw
    $res = @{
        ok = $true
        services = @()
        tasks = @()
        apps = @()
    }

    if ($req.action -eq 'stop') {
        foreach ($t in @($req.tasks)) {
            $tp = if ($t.task_path) { $t.task_path } else { '\' }
            $item = @{
                task_name = $t.task_name
                task_path = $tp
                label = $t.label
                found = $false
                was_enabled = $false
                was_active = $false
                ok = $true
                error = $null
            }
            try {
                $st = @(Get-ScheduledTask -TaskPath $tp -TaskName $t.task_name -ErrorAction SilentlyContinue |
                    Where-Object TaskName -CEQ $t.task_name)
                if ($st.Count -eq 1) {
                    $task = $st[0]
                    $item.found = $true
                    $item.was_enabled = [bool]$task.Settings.Enabled
                    $matched = @(Find-MatchedPids $t.stop_processes $false)
                    $item.was_active = ($task.State -eq 'Running') -or ($matched.Count -gt 0)
                    if ($item.was_enabled) {
                        Disable-ScheduledTask -InputObject $task | Out-Null
                    }
                    if ($task.State -eq 'Running') {
                        Stop-ScheduledTask -InputObject $task -ErrorAction SilentlyContinue
                    }
                    if ($matched.Count -gt 0) {
                        Stop-ProcTree $matched
                    }
                } else {
                    # Даже если задачи нет, проверим перечисленные процессы.
                    $matched = @(Find-MatchedPids $t.stop_processes $false)
                    if ($matched.Count -gt 0) {
                        $item.was_active = $true
                        Stop-ProcTree $matched
                    }
                }
            } catch {
                $item.ok = $false
                $item.error = $_.Exception.Message
            }
            $res.tasks += $item
        }

        foreach ($a in @($req.apps)) {
            $item = @{ label = $a.label; ok = $true; error = $null; stopped = $false }
            try {
                $specs = @()
                foreach ($n in @($a.process_names)) { if ($n) { $specs += [PSCustomObject]@{ name = $n } } }
                $pids = @(Find-MatchedPids $specs ([bool]$a.session_only))
                if ($pids.Count -gt 0) {
                    Stop-ProcTree $pids
                    $item.stopped = $true
                }
            } catch {
                $item.ok = $false
                $item.error = $_.Exception.Message
            }
            $res.apps += $item
        }

        foreach ($s in @($req.services)) {
            $item = @{ name = $s.name; label = $s.label; was_running = $false; ok = $true; error = $null }
            try {
                $svc = Get-Service -Name $s.name -ErrorAction SilentlyContinue
                if ($svc -and $svc.Status -eq 'Running') {
                    $item.was_running = $true
                    Stop-Service -Name $s.name -Force -ErrorAction Stop
                    $svc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(30))
                }
            } catch {
                $item.ok = $false
                $item.error = $_.Exception.Message
            }
            $res.services += $item
        }
    } elseif ($req.action -eq 'restore') {
        # Службы запускаем в обратном порядке (например, сначала сервер БД, затем его сторож).
        $svcs = @($req.services)
        [Array]::Reverse($svcs)
        foreach ($s in $svcs) {
            $item = @{ name = $s.name; label = $s.label; ok = $true; error = $null }
            try {
                $svc = Get-Service -Name $s.name -ErrorAction Stop
                if ($svc.Status -ne 'Running') {
                    Start-Service -Name $s.name -ErrorAction Stop
                    $svc.WaitForStatus('Running', [TimeSpan]::FromSeconds(30))
                }
            } catch {
                $item.ok = $false
                $item.error = $_.Exception.Message
            }
            $res.services += $item
        }

        foreach ($t in @($req.tasks)) {
            $tp = if ($t.task_path) { $t.task_path } else { '\' }
            $item = @{ task_name = $t.task_name; task_path = $tp; label = $t.label; ok = $true; error = $null }
            try {
                $st = @(Get-ScheduledTask -TaskPath $tp -TaskName $t.task_name -ErrorAction Stop |
                    Where-Object TaskName -CEQ $t.task_name)
                if ($st.Count -ne 1) { throw "Задача $($t.task_name) не найдена." }
                $task = $st[0]
                if ($t.was_enabled -and !$task.Settings.Enabled) {
                    Enable-ScheduledTask -InputObject $task | Out-Null
                }
                if ($t.was_active -and $t.restart_if_active -and $task.State -ne 'Running') {
                    Start-ScheduledTask -InputObject $task
                }
            } catch {
                $item.ok = $false
                $item.error = $_.Exception.Message
            }
            $res.tasks += $item
        }

        foreach ($a in @($req.apps)) {
            $item = @{ label = $a.label; ok = $true; error = $null }
            try {
                if ($a.launch -and $a.launch.kind -eq 'task') {
                    $tp = if ($a.launch.task_path) { $a.launch.task_path } else { '\' }
                    Start-ScheduledTask -TaskPath $tp -TaskName $a.launch.task_name
                } elseif ($a.launch -and $a.launch.kind -eq 'tasks') {
                    foreach ($lt in @($a.launch.tasks)) {
                        $tp = if ($lt.task_path) { $lt.task_path } else { '\' }
                        Start-ScheduledTask -TaskPath $tp -TaskName $lt.task_name
                    }
                } elseif ($a.captured_exe -and [IO.File]::Exists($a.captured_exe)) {
                    $argList = @($a.launch.args)
                    if ($argList.Count -gt 0) {
                        Start-Process -FilePath $a.captured_exe -ArgumentList $argList | Out-Null
                    } else {
                        Start-Process -FilePath $a.captured_exe | Out-Null
                    }
                }
            } catch {
                $item.ok = $false
                $item.error = $_.Exception.Message
            }
            $res.apps += $item
        }
    }

    Write-JsonOut $res
} catch {
    Write-JsonOut @{ ok = $false; error = $_.Exception.Message; services = @(); tasks = @(); apps = @() }
    exit 1
}
'@

    try {
        Write-Utf8NoBom $inFile ($payload | ConvertTo-Json -Depth 10 -Compress)
        # PowerShell 5.1 требует UTF-8 BOM для -File, чтобы корректно читать кириллицу.
        [IO.File]::WriteAllText($psFile, $elevScript, [Text.UTF8Encoding]::new($true))
        try {
            $proc = Start-Process -FilePath "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" `
                -Verb RunAs -WindowStyle Hidden -Wait -PassThru `
                -ArgumentList @('-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', $psFile, '-InPath', $inFile, '-OutPath', $outFile)
        } catch [System.ComponentModel.Win32Exception] {
            if ($_.Exception.NativeErrorCode -eq 1223) {
                throw 'UAC_CANCELLED'
            }
            throw
        } catch {
            if ($_.Exception.InnerException -and $_.Exception.InnerException.NativeErrorCode -eq 1223) {
                throw 'UAC_CANCELLED'
            }
            throw
        }
        if (![IO.File]::Exists($outFile)) {
            throw "Повышенный помощник завершился без результата (код $($proc.ExitCode))."
        }
        Read-Utf8Json $outFile
    } finally {
        foreach ($f in @($inFile, $outFile, $psFile)) {
            if ([IO.File]::Exists($f)) { [IO.File]::Delete($f) }
        }
    }
}

# ─── app launcher ────────────────────────────────────────────────────────────

function Launch-App($appSpec, $appState) {
    $launch = $appSpec.launch
    if (!$launch -or $launch.kind -eq 'none') { return }
    switch ($launch.kind) {
        'captured_exe' {
            $exe = if ($appState.captured_exe) { $appState.captured_exe } elseif ($launch.fallback_path) { Expand-Path $launch.fallback_path } else { $null }
            if (!$exe -or ![IO.File]::Exists($exe)) { throw "Не найден исполняемый файл для $($appSpec.label)." }
            $argsList = @($launch.args | Where-Object { $null -ne $_ -and $_ -ne '' })
            $wd = if ($launch.workdir) { Expand-Path $launch.workdir } else { [IO.Path]::GetDirectoryName($exe) }
            if ($argsList.Count -gt 0) {
                Start-Process -FilePath $exe -ArgumentList $argsList -WorkingDirectory $wd | Out-Null
            } else {
                Start-Process -FilePath $exe -WorkingDirectory $wd | Out-Null
            }
        }
        'exe' {
            $exe = Expand-Path $launch.path
            if (!$exe -or ![IO.File]::Exists($exe)) { throw "Не найден файл $exe." }
            $argsList = @($launch.args | Where-Object { $null -ne $_ -and $_ -ne '' })
            $wd = if ($launch.workdir) { Expand-Path $launch.workdir } else { [IO.Path]::GetDirectoryName($exe) }
            if ($argsList.Count -gt 0) {
                Start-Process -FilePath $exe -ArgumentList $argsList -WorkingDirectory $wd | Out-Null
            } else {
                Start-Process -FilePath $exe -WorkingDirectory $wd | Out-Null
            }
        }
        'shell_app' {
            if (!$launch.aumid) { throw "Не указан AUMID для $($appSpec.label)." }
            Start-Process -FilePath 'explorer.exe' -ArgumentList "shell:AppsFolder\$($launch.aumid)" | Out-Null
        }
        'task' {
            $tp = if ($launch.task_path) { $launch.task_path } else { '\' }
            $t = Get-PauseTask $tp $launch.task_name
            if ($t.State -ne 'Running') { Start-ScheduledTask -InputObject $t }
        }
        'tasks' {
            foreach ($lt in @($launch.tasks)) {
                $tp = if ($lt.task_path) { $lt.task_path } else { '\' }
                $t = Get-PauseTask $tp $lt.task_name
                if ($t.State -ne 'Running') { Start-ScheduledTask -InputObject $t }
            }
        }
        'script' {
            $sp = Expand-Path $launch.path
            if (!$sp -or ![IO.File]::Exists($sp)) { throw "Не найден скрипт $sp." }
            Start-Process -FilePath "$env:SystemRoot\System32\wscript.exe" -ArgumentList "`"$sp`"" -WindowStyle Hidden | Out-Null
        }
        default { throw "Неизвестный способ запуска $($launch.kind)." }
    }
}

# ─── main ────────────────────────────────────────────────────────────────────

$mutex = [Threading.Mutex]::new($false, 'Local\ProjectsControlGameMode')
$ownsMutex = $false
try {
    try { $ownsMutex = $mutex.WaitOne([TimeSpan]::FromMinutes(8)) }
    catch [Threading.AbandonedMutexException] { $ownsMutex = $true }
    if (!$ownsMutex) { throw 'Предыдущая операция игрового режима ещё выполняется.' }

    $inputData = ConvertFrom-Json -InputObject $env:PC_GAME_MODE_INPUT
    $cfg = $inputData.config
    $session = $inputData.session
    $result = $null

    switch ($inputData.action) {
        'snapshot' {
            $allProcs = Get-AllCimProcesses
            $allTasks = @(Get-ScheduledTask -ErrorAction SilentlyContinue)
            $allServices = @{}
            foreach ($sv in @(Get-Service -ErrorAction SilentlyContinue)) {
                $allServices[$sv.Name.ToLowerInvariant()] = $sv
            }

            # 1. Hyper-V VMs
            $vmList = @()
            if ($cfg.PSObject.Properties['vms'] -and $cfg.vms) {
                $excludeSet = @($cfg.vms.exclude)
                $allVms = @(Get-VM -ComputerName localhost -ErrorAction Stop)
                $selected = @()
                if ($cfg.vms.all_running) {
                    $selected = @($allVms | Where-Object { $_.State -notin 'Off', 'Saved' -and ($excludeSet -notcontains $_.Name) })
                }
                foreach ($explicitName in @($cfg.vms.names)) {
                    if ($selected.Name -notcontains $explicitName) {
                        $m = @($allVms | Where-Object Name -CEQ $explicitName)
                        if ($m.Count -eq 1) { $selected += $m[0] }
                    }
                }
                foreach ($vm in $selected) {
                    if ($vm.State -notin 'Off', 'Saved', 'Running') {
                        throw "$($vm.Name): состояние $($vm.State). Дождись завершения перехода ВМ."
                    }
                    $ov = if ($cfg.vms.overrides -and $cfg.vms.overrides.PSObject.Properties[$vm.Name]) {
                        $cfg.vms.overrides.$($vm.Name)
                    } else { $null }
                    $stopTo  = if ($ov -and $ov.stop_timeout_sec)  { [int]$ov.stop_timeout_sec }  elseif ($cfg.vms.stop_timeout_sec)  { [int]$cfg.vms.stop_timeout_sec }  else { 90 }
                    $startTo = if ($ov -and $ov.start_timeout_sec) { [int]$ov.start_timeout_sec } elseif ($cfg.vms.start_timeout_sec) { [int]$cfg.vms.start_timeout_sec } else { 30 }
                    $readyTo = if ($ov -and $ov.ready_timeout_sec) { [int]$ov.ready_timeout_sec } elseif ($cfg.vms.ready_timeout_sec) { [int]$cfg.vms.ready_timeout_sec } else { 120 }
                    $vmList += @{
                        name = $vm.Name
                        was_running = ($vm.State -eq 'Running')
                        pending_restore = $false
                        stop_timeout_sec = $stopTo
                        start_timeout_sec = $startTo
                        ready_timeout_sec = $readyTo
                    }
                }
            }

            # 2. Docker + WSL
            $dockerState = @{
                enabled = [bool]($cfg.PSObject.Properties['docker_wsl'] -and $cfg.docker_wsl -and $cfg.docker_wsl.enabled)
                docker_was_running = $false
                wsl_was_running = $false
                pending_restore = $false
            }
            if ($dockerState.enabled) {
                $dSpecs = @($cfg.docker_wsl.process_names | ForEach-Object { [PSCustomObject]@{ name = $_ } })
                $dMatched = @(Get-MatchingProcesses $dSpecs $false $allProcs)
                $wMatched = @(Get-MatchingProcesses @([PSCustomObject]@{ name = 'vmmemWSL' }) $false $allProcs)
                $dockerState.docker_was_running = ($dMatched.Count -gt 0)
                $dockerState.wsl_was_running = ($wMatched.Count -gt 0)
            }

            # 3. Pause-file HTTP services
            $pauseList = @()
            foreach ($psvc in @($cfg.pause_services)) {
                Validate-PauseService $psvc
                $pf = Expand-Path $psvc.pause_file
                if ([IO.File]::Exists($pf)) { throw "У службы $($psvc.label) уже установлена пауза." }
                $proc = Get-PauseServiceProcess $psvc
                $tp = if ($psvc.PSObject.Properties['task_path'] -and $psvc.task_path) { $psvc.task_path } else { '\' }
                $task = Get-PauseTask $tp $psvc.task_name
                if ($proc) {
                    if (!$task.Settings.Enabled) { throw "Для восстановления $($psvc.label) нужна включённая задача." }
                    Invoke-PauseApi $psvc $psvc.health_path 'GET'
                } elseif ($task.State -eq 'Running') {
                    throw "Служба $($psvc.label) ещё запускается. Повтори попытку после запуска."
                }
                $pauseList += @{
                    label = $psvc.label
                    was_running = [bool]$proc
                    pending_restore = $false
                }
            }

            # 4. Scheduled tasks
            $taskList = @()
            foreach ($tspec in @($cfg.scheduled_tasks)) {
                $tp = if ($tspec.PSObject.Properties['task_path'] -and $tspec.task_path) { $tspec.task_path } else { '\' }
                $elev = [bool]($tspec.PSObject.Properties['elevated'] -and $tspec.elevated)
                $matched = @(Get-MatchingProcesses $tspec.stop_processes $false $allProcs)
                $st = @($allTasks | Where-Object { $_.TaskPath -ceq $tp -and $_.TaskName -ceq $tspec.task_name })
                if ($st.Count -eq 1) {
                    $task = $st[0]
                    $wasEnabled = [bool]$task.Settings.Enabled
                    $wasActive = ($task.State -eq 'Running') -or ($matched.Count -gt 0)
                    $taskList += @{
                        label = $tspec.label
                        task_name = $tspec.task_name
                        task_path = $tp
                        elevated = $elev
                        found = $true
                        was_enabled = $wasEnabled
                        was_active = $wasActive
                        pending_restore = $false
                    }
                } elseif ($elev) {
                    # Задача SYSTEM может быть скрыта от обычного пользователя — точный снимок сделает повышенный шаг.
                    $taskList += @{
                        label = $tspec.label
                        task_name = $tspec.task_name
                        task_path = $tp
                        elevated = $true
                        found = $true
                        was_enabled = $true
                        was_active = ($matched.Count -gt 0)
                        pending_restore = $false
                    }
                } else {
                    $taskList += @{
                        label = $tspec.label
                        task_name = $tspec.task_name
                        task_path = $tp
                        elevated = $false
                        found = $false
                        was_enabled = $false
                        was_active = ($matched.Count -gt 0)
                        pending_restore = $false
                    }
                }
            }

            # 5. Windows services
            $winSvcList = @()
            foreach ($ws in @($cfg.windows_services)) {
                $key = $ws.name.ToLowerInvariant()
                $svc = if ($allServices.ContainsKey($key)) { $allServices[$key] } else { $null }
                $winSvcList += @{
                    name = $ws.name
                    label = $ws.label
                    found = ($null -ne $svc)
                    was_running = ($null -ne $svc -and $svc.Status -eq 'Running')
                    pending_restore = $false
                }
            }

            # 6. GUI / standalone apps
            $appList = @()
            foreach ($app in @($cfg.apps)) {
                $matched = @(Get-AppMatchingProcesses $app $allProcs)
                $detected = $false
                if ($app.PSObject.Properties['detect_process'] -and $app.detect_process) {
                    $dp = $app.detect_process.ToLowerInvariant()
                    $detected = @($matched | Where-Object { [IO.Path]::GetFileNameWithoutExtension($_.Name).ToLowerInvariant() -eq $dp }).Count -gt 0
                } else {
                    $detected = ($matched.Count -gt 0)
                }
                $exe = Capture-AppExecutable $app $matched
                $appList += @{
                    label = $app.label
                    elevated = [bool]($app.PSObject.Properties['elevated'] -and $app.elevated)
                    restore_late = [bool]($app.PSObject.Properties['restore_late'] -and $app.restore_late)
                    was_running = $detected
                    captured_exe = $exe
                    pending_restore = $false
                }
            }

            $result = @{
                vms = $vmList
                docker_wsl = $dockerState
                pause_services = $pauseList
                scheduled_tasks = $taskList
                windows_services = $winSvcList
                apps = $appList
            }
        }

        'stop_elevated' {
            $elevServices = @($session.windows_services | Where-Object { $_.was_running })
            $elevTaskStates = @($session.scheduled_tasks | Where-Object { $_.elevated -and ($_.was_enabled -or $_.was_active) })
            $elevTaskSpecs = @()
            foreach ($ts in $elevTaskStates) {
                $spec = @($cfg.scheduled_tasks | Where-Object { $_.task_name -ceq $ts.task_name -and $_.elevated }) | Select-Object -First 1
                if ($spec) { $elevTaskSpecs += $spec }
            }
            $elevAppStates = @($session.apps | Where-Object { $_.elevated -and $_.was_running })
            $elevAppSpecs = @()
            foreach ($as in $elevAppStates) {
                $spec = @($cfg.apps | Where-Object { $_.label -ceq $as.label -and $_.elevated }) | Select-Object -First 1
                if ($spec) { $elevAppSpecs += $spec }
            }

            if ($elevServices.Count -eq 0 -and $elevTaskSpecs.Count -eq 0 -and $elevAppSpecs.Count -eq 0) {
                $result = @{ skipped = $true; services = @(); tasks = @(); apps = @() }
            } else {
                $payload = @{
                    action = 'stop'
                    services = $elevServices
                    tasks = $elevTaskSpecs
                    apps = $elevAppSpecs
                }
                $r = Invoke-ElevatedBatch 'stop' $payload
                $result = @{
                    skipped = $false
                    ok = $r.ok
                    error = if ($r.PSObject.Properties['error']) { $r.error } else { $null }
                    services = @(To-Array $r.services)
                    tasks = @(To-Array $r.tasks)
                    apps = @(To-Array $r.apps)
                }
            }
        }

        'stop_tasks' {
            $items = @()
            foreach ($ts in @($session.scheduled_tasks | Where-Object { !$_.elevated })) {
                $spec = @($cfg.scheduled_tasks | Where-Object { $_.task_name -ceq $ts.task_name -and !$_.elevated }) | Select-Object -First 1
                if (!$spec) { continue }
                if (!$ts.was_enabled -and !$ts.was_active) {
                    $items += @{ task_name = $ts.task_name; label = $ts.label; state = 'originally_off'; ok = $true; error = $null; touched = $false }
                    continue
                }
                $ok = $true; $err = $null
                try {
                    if ($ts.found) {
                        $task = Get-PauseTask $ts.task_path $ts.task_name
                        if ($ts.was_enabled -and $task.Settings.Enabled) {
                            Disable-ScheduledTask -InputObject $task | Out-Null
                        }
                        if ($task.State -eq 'Running') {
                            Stop-ScheduledTask -InputObject $task -ErrorAction SilentlyContinue
                        }
                    }
                    if ($spec.stop_processes -and @($spec.stop_processes).Count -gt 0) {
                        # Убиваем по списку по порядку, чтобы сторожа умирали до подопечных.
                        foreach ($pspec in @($spec.stop_processes)) {
                            $matched = @(Get-MatchingProcesses @($pspec) $false)
                            if ($matched.Count -gt 0) {
                                $pids = @($matched | ForEach-Object { [int]$_.ProcessId })
                                Stop-ProcessList $pids $false $true 1.0
                            }
                        }
                    }
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $items += @{
                    task_name = $ts.task_name
                    label = $ts.label
                    state = if ($ok) { 'stopped' } else { 'failed' }
                    ok = $ok
                    error = $err
                    touched = $ok
                }
            }
            $result = @{ items = $items }
        }

        'stop_pause_services' {
            $items = @()
            foreach ($ps in @($session.pause_services)) {
                $spec = @($cfg.pause_services | Where-Object { $_.label -ceq $ps.label }) | Select-Object -First 1
                if (!$spec) { continue }
                $ok = $true; $err = $null
                try {
                    Validate-PauseService $spec
                    $pf = Expand-Path $spec.pause_file
                    $tp = if ($spec.PSObject.Properties['task_path'] -and $spec.task_path) { $spec.task_path } else { '\' }
                    Set-PauseMarker $pf $session.id
                    $timer = [Diagnostics.Stopwatch]::StartNew()
                    $stopping = $null
                    do {
                        $proc = Get-PauseServiceProcess $spec
                        if ($proc -and (!$stopping -or $stopping.HasExited -or $stopping.Id -ne $proc.Id)) {
                            Invoke-PauseApi $spec $spec.shutdown_path 'POST'
                            $stopping = $proc
                        }
                        $taskRunning = (Get-PauseTask $tp $spec.task_name).State -eq 'Running'
                        if ((!$stopping -or $stopping.HasExited) -and !(Get-PauseServiceProcess $spec) -and !$taskRunning) { break }
                        Start-Sleep -Milliseconds 450
                        if ($timer.Elapsed.TotalSeconds -ge 35) { throw "Служба $($spec.label) или её сторож не завершились." }
                    } while ($true)
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $items += @{
                    label = $ps.label
                    state = if (!$ok) { 'failed' } elseif ($ps.was_running) { 'stopped' } else { 'originally_off' }
                    ok = $ok
                    error = $err
                    touched = $true
                }
            }
            $result = @{ items = $items }
        }

        'stop_apps' {
            $items = @()
            foreach ($as in @($session.apps | Where-Object { !$_.elevated })) {
                $spec = @($cfg.apps | Where-Object { $_.label -ceq $as.label -and !$_.elevated }) | Select-Object -First 1
                if (!$spec) { continue }
                if (!$as.was_running) {
                    $items += @{ label = $as.label; state = 'originally_off'; ok = $true; error = $null; touched = $false }
                    continue
                }
                $ok = $true; $err = $null
                try {
                    $matched = @(Get-AppMatchingProcesses $spec)
                    if ($matched.Count -gt 0) {
                        $pids = @($matched | ForEach-Object { [int]$_.ProcessId })
                        $grace = [bool]($spec.PSObject.Properties['graceful_close'] -and $spec.graceful_close)
                        $tree = if ($spec.PSObject.Properties['kill_tree']) { [bool]$spec.kill_tree } else { $true }
                        Stop-ProcessList $pids $grace $tree 3.5
                    }
                    # Проверка повторным проходом: если остались процессы-помощники из списка, добиваем.
                    Start-Sleep -Milliseconds 300
                    $left = @(Get-AppMatchingProcesses $spec)
                    if ($left.Count -gt 0) {
                        $lpids = @($left | ForEach-Object { [int]$_.ProcessId })
                        Stop-ProcessList $lpids $false $true 1.0
                    }
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $items += @{
                    label = $as.label
                    state = if ($ok) { 'stopped' } else { 'failed' }
                    ok = $ok
                    error = $err
                    touched = $ok
                }
            }
            $result = @{ items = $items }
        }

        'stop_docker_wsl' {
            $dw = $session.docker_wsl
            if (!$dw.enabled -or (!$dw.docker_was_running -and !$dw.wsl_was_running)) {
                $result = @{ state = 'originally_off'; ok = $true; error = $null; touched = $false }
            } else {
                $ok = $true; $err = $null
                try {
                    if ($dw.docker_was_running) {
                        $dSpecs = @($cfg.docker_wsl.process_names | ForEach-Object { [PSCustomObject]@{ name = $_ } })
                        $matched = @(Get-MatchingProcesses $dSpecs $false)
                        if ($matched.Count -gt 0) {
                            $pids = @($matched | ForEach-Object { [int]$_.ProcessId })
                            Stop-ProcessList $pids $true $true 5.0
                        }
                    }
                    if ($cfg.docker_wsl.wsl_shutdown) {
                        & "$env:SystemRoot\System32\wsl.exe" --shutdown 2>&1 | Out-Null
                    }
                    $timeout = if ($cfg.docker_wsl.stop_timeout_sec) { [int]$cfg.docker_wsl.stop_timeout_sec } else { 30 }
                    Wait-Until {
                        !(Get-Process -Name 'vmmemWSL' -ErrorAction SilentlyContinue)
                    } $timeout 'WSL2 (vmmemWSL) не завершилась вовремя.'
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $result = @{
                    state = if ($ok) { 'stopped' } else { 'failed' }
                    ok = $ok
                    error = $err
                    touched = $ok
                }
            }
        }

        'stop_vms' {
            $items = @()
            $toStop = @(To-Array ($session.vms | Where-Object { $_.was_running }))
            $jobs = @{}
            $sw = [Diagnostics.Stopwatch]::StartNew()
            foreach ($vs in $toStop) {
                try {
                    $vm = @(Get-VM -ComputerName localhost -Name $vs.name | Where-Object Name -CEQ $vs.name)
                    if ($vm.Count -ne 1) { throw "ВМ $($vs.name) недоступна." }
                    if ($vm[0].State -eq 'Running') {
                        $jobs[$vs.name] = Stop-VM -VM $vm[0] -Confirm:$false -AsJob
                    }
                } catch {
                    $items += @{ name = $vs.name; state = 'failed'; ok = $false; error = $_.Exception.Message; touched = $false }
                }
            }
            foreach ($vs in $toStop) {
                if (@($items | Where-Object { $_.name -ceq $vs.name }).Count -gt 0) { continue }
                $ok = $true; $err = $null
                try {
                    $timeout = if ($vs.stop_timeout_sec) { [int]$vs.stop_timeout_sec } else { 90 }
                    $remain = [Math]::Max(5, $timeout - [int]$sw.Elapsed.TotalSeconds)
                    if ($jobs.ContainsKey($vs.name)) {
                        $null = Wait-Job -Job $jobs[$vs.name] -Timeout $remain
                        if ($jobs[$vs.name].State -eq 'Failed') {
                            Receive-Job -Job $jobs[$vs.name] -ErrorAction Stop | Out-Null
                        }
                        Remove-Job -Job $jobs[$vs.name] -Force -ErrorAction SilentlyContinue
                    }
                    $remain2 = [Math]::Max(5, $timeout - [int]$sw.Elapsed.TotalSeconds)
                    Wait-Until {
                        $cur = @(Get-VM -ComputerName localhost -Name $vs.name | Where-Object Name -CEQ $vs.name)
                        $cur.Count -eq 1 -and $cur[0].State -eq 'Off'
                    } $remain2 "$($vs.name) не перешла в состояние Off."
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $items += @{
                    name = $vs.name
                    state = if ($ok) { 'stopped' } else { 'failed' }
                    ok = $ok
                    error = $err
                    touched = $ok
                }
            }
            $result = @{ items = $items }
        }

        'restore_vms' {
            $items = @()
            foreach ($vs in @($session.vms | Where-Object { $_.pending_restore })) {
                $ok = $true; $err = $null
                try {
                    Wait-Until {
                        $cur = @(Get-VM -ComputerName localhost -Name $vs.name | Where-Object Name -CEQ $vs.name)
                        $cur.Count -eq 1 -and $cur[0].State -in 'Off', 'Running'
                    } 30 "$($vs.name) ещё переключается."
                    $vm = @(Get-VM -ComputerName localhost -Name $vs.name | Where-Object Name -CEQ $vs.name)[0]
                    if ($vm.State -eq 'Off') {
                        Start-VM -VM $vm -Confirm:$false | Out-Null
                    }
                    $startTo = if ($vs.start_timeout_sec) { [int]$vs.start_timeout_sec } else { 30 }
                    Wait-Until {
                        $cur = @(Get-VM -ComputerName localhost -Name $vs.name | Where-Object Name -CEQ $vs.name)
                        $cur.Count -eq 1 -and $cur[0].State -eq 'Running'
                    } $startTo "$($vs.name) не запустилась."
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $items += @{
                    name = $vs.name
                    state = if ($ok) { 'waiting_for_guest' } else { 'failed' }
                    ok = $ok
                    error = $err
                }
            }
            $result = @{ items = $items }
        }

        'restore_elevated' {
            $svcs = @($session.windows_services | Where-Object { $_.pending_restore })
            $tasks = @()
            foreach ($ts in @($session.scheduled_tasks | Where-Object { $_.elevated -and $_.pending_restore })) {
                $spec = @($cfg.scheduled_tasks | Where-Object { $_.task_name -ceq $ts.task_name -and $_.elevated }) | Select-Object -First 1
                $tasks += @{
                    task_name = $ts.task_name
                    task_path = $ts.task_path
                    label = $ts.label
                    was_enabled = $ts.was_enabled
                    was_active = $ts.was_active
                    restart_if_active = if ($spec) { [bool]$spec.restart_if_active } else { $true }
                }
            }
            $apps = @()
            foreach ($as in @($session.apps | Where-Object { $_.elevated -and $_.pending_restore })) {
                $spec = @($cfg.apps | Where-Object { $_.label -ceq $as.label -and $_.elevated }) | Select-Object -First 1
                if ($spec) {
                    $apps += @{
                        label = $as.label
                        captured_exe = $as.captured_exe
                        launch = $spec.launch
                    }
                }
            }
            if ($svcs.Count -eq 0 -and $tasks.Count -eq 0 -and $apps.Count -eq 0) {
                $result = @{ skipped = $true; services = @(); tasks = @(); apps = @() }
            } else {
                $r = Invoke-ElevatedBatch 'restore' @{
                    action = 'restore'
                    services = $svcs
                    tasks = $tasks
                    apps = $apps
                }
                $result = @{
                    skipped = $false
                    ok = $r.ok
                    error = if ($r.PSObject.Properties['error']) { $r.error } else { $null }
                    services = @(To-Array $r.services)
                    tasks = @(To-Array $r.tasks)
                    apps = @(To-Array $r.apps)
                }
            }
        }

        'restore_docker_wsl' {
            $dw = $session.docker_wsl
            if (!$dw.pending_restore) {
                $result = @{ state = 'originally_off'; ok = $true; error = $null }
            } else {
                $ok = $true; $err = $null
                try {
                    if ($dw.docker_was_running) {
                        $exe = Expand-Path $cfg.docker_wsl.docker_desktop_exe
                        if (!$exe -or ![IO.File]::Exists($exe)) { throw "Docker Desktop не найден: $exe" }
                        $running = Get-Process -Name 'Docker Desktop' -ErrorAction SilentlyContinue
                        if (!$running) {
                            Start-Process -FilePath $exe -WorkingDirectory ([IO.Path]::GetDirectoryName($exe)) | Out-Null
                        }
                    }
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $result = @{
                    state = if ($ok) { 'restored' } else { 'failed' }
                    ok = $ok
                    error = $err
                }
            }
        }

        'restore_pause_services' {
            $items = @()
            foreach ($ps in @($session.pause_services | Where-Object { $_.pending_restore })) {
                $spec = @($cfg.pause_services | Where-Object { $_.label -ceq $ps.label }) | Select-Object -First 1
                if (!$spec) { continue }
                $ok = $true; $err = $null
                try {
                    $pf = Expand-Path $spec.pause_file
                    $tp = if ($spec.PSObject.Properties['task_path'] -and $spec.task_path) { $spec.task_path } else { '\' }
                    Release-PauseMarker $pf $session.id
                    if ($ps.was_running) {
                        $task = Get-PauseTask $tp $spec.task_name
                        if (!(Get-PauseServiceProcess $spec) -and $task.State -ne 'Running') {
                            Start-ScheduledTask -InputObject $task
                        }
                        Wait-Until {
                            if (!(Get-PauseServiceProcess $spec)) { return $false }
                            try { Invoke-PauseApi $spec $spec.health_path 'GET'; return $true } catch { return $false }
                        } 60 "Служба $($spec.label) не ответила после запуска."
                    }
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $items += @{
                    label = $ps.label
                    state = if (!$ok) { 'failed' } elseif ($ps.was_running) { 'service_ready' } else { 'originally_off' }
                    ok = $ok
                    error = $err
                }
            }
            $result = @{ items = $items }
        }

        'restore_tasks' {
            $items = @()
            foreach ($ts in @($session.scheduled_tasks | Where-Object { !$_.elevated -and $_.pending_restore })) {
                $spec = @($cfg.scheduled_tasks | Where-Object { $_.task_name -ceq $ts.task_name -and !$_.elevated }) | Select-Object -First 1
                if (!$spec) { continue }
                $ok = $true; $err = $null
                try {
                    if ($ts.found) {
                        $task = Get-PauseTask $ts.task_path $ts.task_name
                        if ($ts.was_enabled -and !$task.Settings.Enabled) {
                            Enable-ScheduledTask -InputObject $task | Out-Null
                        }
                        if ($ts.was_active -and $spec.restart_if_active -and $task.State -ne 'Running') {
                            Start-ScheduledTask -InputObject $task
                        }
                    }
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $items += @{
                    task_name = $ts.task_name
                    label = $ts.label
                    state = if ($ok) { 'restored' } else { 'failed' }
                    ok = $ok
                    error = $err
                }
            }
            $result = @{ items = $items }
        }

        'restore_apps' {
            $lateFilter = [bool]($inputData.PSObject.Properties['late'] -and $inputData.late)
            $items = @()
            foreach ($as in @($session.apps | Where-Object { !$_.elevated -and $_.pending_restore -and ([bool]$_.restore_late -eq $lateFilter) })) {
                $spec = @($cfg.apps | Where-Object { $_.label -ceq $as.label -and !$_.elevated }) | Select-Object -First 1
                if (!$spec) { continue }
                $ok = $true; $err = $null
                try {
                    $already = @(Get-AppMatchingProcesses $spec)
                    if ($already.Count -eq 0) {
                        Launch-App $spec $as
                    }
                } catch {
                    $ok = $false; $err = $_.Exception.Message
                }
                $items += @{
                    label = $as.label
                    state = if ($ok) { 'restored' } else { 'failed' }
                    ok = $ok
                    error = $err
                }
            }
            $result = @{ items = $items }
        }

        'ready_vms' {
            $items = @()
            $pending = @($session.vms | Where-Object { $_.pending_restore })
            if ($pending.Count -gt 0) {
                $maxTimeout = 120
                foreach ($vs in $pending) {
                    if ($vs.ready_timeout_sec -and [int]$vs.ready_timeout_sec -gt $maxTimeout) {
                        $maxTimeout = [int]$vs.ready_timeout_sec
                    }
                }
                $readyMap = @{}
                $sw = [Diagnostics.Stopwatch]::StartNew()
                do {
                    $allDone = $true
                    foreach ($vs in $pending) {
                        if ($readyMap[$vs.name]) { continue }
                        $cur = @(Get-VM -ComputerName localhost -Name $vs.name -ErrorAction SilentlyContinue | Where-Object Name -CEQ $vs.name)
                        if ($cur.Count -eq 1 -and $cur[0].State -eq 'Running' -and $cur[0].Heartbeat -in 'OkApplicationsUnknown', 'OkApplicationsHealthy') {
                            $readyMap[$vs.name] = $true
                        } else {
                            $allDone = $false
                        }
                    }
                    if ($allDone) { break }
                    Start-Sleep -Milliseconds 600
                } while ($sw.Elapsed.TotalSeconds -lt $maxTimeout)

                foreach ($vs in $pending) {
                    if ($readyMap[$vs.name]) {
                        $items += @{ name = $vs.name; state = 'guest_ready'; ok = $true; error = $null }
                    } else {
                        $items += @{ name = $vs.name; state = 'failed'; ok = $false; error = "$($vs.name): гостевая ОС не подтвердила готовность." }
                    }
                }
            }
            $result = @{ items = $items }
        }

        default { throw 'Неизвестная операция игрового режима+.' }
    }

    [Console]::WriteLine(($result | ConvertTo-Json -Depth 10 -Compress))
} catch {
    [Console]::WriteLine($_.Exception.Message)
    exit 1
} finally {
    if ($ownsMutex) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
