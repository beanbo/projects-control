$ErrorActionPreference = 'Stop'
$WarningPreference = 'SilentlyContinue'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

function Get-TargetVm {
    $matches = @(Get-VM -ComputerName localhost -Name $targets.vm_name |
        Where-Object Name -CEQ $targets.vm_name)
    if ($matches.Count -ne 1) { throw "Виртуальная машина $($targets.vm_name) недоступна." }
    $matches[0]
}

function Get-TargetTask {
    $matches = @(Get-ScheduledTask -TaskPath '\' -TaskName $targets.task_name |
        Where-Object TaskName -CEQ $targets.task_name)
    if ($matches.Count -ne 1) { throw "Задача $($targets.task_name) недоступна." }
    $matches[0]
}

function Get-ServiceProcess {
    $filter = "State = 2 AND LocalPort = $($targets.service_port)"
    $listeners = @(Get-CimInstance -Namespace root/StandardCimv2 -ClassName MSFT_NetTCPConnection -Filter $filter |
        Select-Object -ExpandProperty OwningProcess -Unique)
    if ($listeners.Count -eq 0) { return }
    if ($listeners.Count -gt 1) { throw 'Порт службы используется несколькими процессами.' }
    $ident = Get-CimInstance Win32_Process -Filter "ProcessId = $($listeners[0])"
    $pattern = '(?:^|\s)-m\s+"?{0}"?(?:\s|$)' -f [regex]::Escape($targets.service_module)
    if (!$ident -or $ident.CommandLine -notmatch $pattern) {
        throw 'Порт службы занят другим процессом.'
    }
    Get-Process -Id $ident.ProcessId
}

function Invoke-ServiceApi([string]$route, [string]$method) {
    $req = [Net.HttpWebRequest]::Create("http://127.0.0.1:$($targets.service_port)$route")
    $req.Proxy = $null
    $req.Method = $method
    $req.AllowAutoRedirect = $false
    $req.Timeout = 3000
    $req.ReadWriteTimeout = 3000
    if ($method -eq 'POST') {
        $req.ContentLength = 0
        if ($targets.shutdown_header) {
            $req.Headers.Add($targets.shutdown_header.name, $targets.shutdown_header.value)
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

function Wait-Until([scriptblock]$test, [int]$seconds, [string]$errorText) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if (& $test) { return }
        Start-Sleep -Milliseconds 450
    } while ($timer.Elapsed.TotalSeconds -lt $seconds)
    throw $errorText
}

function Set-PauseFile {
    if ([IO.File]::Exists($pauseFile)) {
        if ([IO.File]::ReadAllText($pauseFile) -ceq $session.id) { return }
        throw 'У службы уже есть другая пауза.'
    }
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($pauseFile)) | Out-Null
    $draft = "$pauseFile.$([guid]::NewGuid()).tmp"
    try {
        [IO.File]::WriteAllText($draft, $session.id)
        [IO.File]::Move($draft, $pauseFile)
    } finally { [IO.File]::Delete($draft) }
}

function Release-PauseFile {
    if (![IO.File]::Exists($pauseFile)) { return }
    if ([IO.File]::ReadAllText($pauseFile) -cne $session.id) {
        throw 'Пауза службы принадлежит другому сеансу.'
    }
    [IO.File]::Delete($pauseFile)
}

function Test-ServiceStopped {
    return (!(Get-ServiceProcess) -and (Get-TargetTask).State -ne 'Running')
}

# Если приложение завершилось раньше дочернего PowerShell, восстановление ждёт его операции.
$mutex = [Threading.Mutex]::new($false, 'Local\ProjectsControlGameMode')
$ownsMutex = $false
try {
    try { $ownsMutex = $mutex.WaitOne([TimeSpan]::FromMinutes(6)) }
    catch [Threading.AbandonedMutexException] { $ownsMutex = $true }
    if (!$ownsMutex) { throw 'Предыдущая операция игрового режима ещё выполняется.' }
    $inputData = ConvertFrom-Json -InputObject $env:PC_GAME_MODE_INPUT
    $targets = $inputData.targets
    $session = $inputData.session
    $pauseFile = [Environment]::ExpandEnvironmentVariables($targets.pause_file)
    if ($targets.vm_name -match '[*?\[\]]' -or !$targets.vm_name -or
        $targets.task_name -match '[*?\[\]\\]' -or !$targets.task_name -or
        !$targets.service_port -or $targets.service_module -notmatch '^[a-zA-Z_][a-zA-Z0-9_.]*$' -or
        $targets.health_path -notmatch '^/(?!/)[a-zA-Z0-9_./-]+$' -or
        $targets.shutdown_path -notmatch '^/(?!/)[a-zA-Z0-9_./-]+$' -or
        ![IO.Path]::IsPathRooted($pauseFile) -or !$pauseFile.EndsWith('.pause')) {
        throw 'Недопустимые параметры целей игрового режима.'
    }
    $result = 'null'
    switch ($inputData.action) {
        'snapshot' {
            $vm = Get-TargetVm
            if ($vm.State -notin 'Off', 'Running') {
                throw "$($vm.Name): состояние $($vm.State). Нужна работающая или выключенная ВМ."
            }
            if ([IO.File]::Exists($pauseFile)) { throw 'У службы уже установлена пауза.' }
            $process = Get-ServiceProcess
            $task = Get-TargetTask
            if ($process) {
                if (!$task.Settings.Enabled) { throw 'Для восстановления службы нужна включённая задача.' }
                Invoke-ServiceApi $targets.health_path 'GET'
            } elseif ($task.State -eq 'Running') {
                throw 'Служба ещё запускается. Повтори попытку после запуска.'
            }
            $result = @{ vm = $vm.State -eq 'Running'; service = [bool]$process } | ConvertTo-Json -Compress
        }
        'stop_vm' {
            $vm = Get-TargetVm
            if ($vm.State -eq 'Running') {
                Stop-VM -VM $vm -Confirm:$false | Out-Null
            }
            Wait-Until { (Get-TargetVm).State -eq 'Off' } 12 "$($vm.Name) не перешла в состояние Off."
        }
        'stop_service' {
            Set-PauseFile
            $timer = [Diagnostics.Stopwatch]::StartNew()
            $stopping = $null
            do {
                $process = Get-ServiceProcess
                if ($process -and (!$stopping -or $stopping.HasExited -or $stopping.Id -ne $process.Id)) {
                    Invoke-ServiceApi $targets.shutdown_path 'POST'
                    $stopping = $process
                }
                if ((!$stopping -or $stopping.HasExited) -and (Test-ServiceStopped)) { break }
                Start-Sleep -Milliseconds 450
                if ($timer.Elapsed.TotalSeconds -ge 35) { throw 'Служба или её сторож не завершились.' }
            } while ($true)
        }
        'verify_stopped' {
            Wait-Until { (Get-TargetVm).State -eq 'Off' -and (Test-ServiceStopped) } 5 'Цели игрового режима снова запущены.'
        }
        'restore_vm' {
            Wait-Until { (Get-TargetVm).State -in 'Off', 'Running' } 30 'Виртуальная машина ещё переключается.'
            $vm = Get-TargetVm
            if ($vm.State -eq 'Off') {
                Start-VM -VM $vm -Confirm:$false | Out-Null
            }
            Wait-Until { (Get-TargetVm).State -eq 'Running' } 20 "$($vm.Name) не запустилась."
        }
        'ready_vm' {
            Wait-Until {
                $vm = Get-TargetVm
                $vm.State -eq 'Running' -and $vm.Heartbeat -in 'OkApplicationsUnknown', 'OkApplicationsHealthy'
            } 45 'Виртуальная машина запущена, но гостевая ОС ещё не подтвердила готовность.'
        }
        'restore_service' {
            Release-PauseFile
            if ($session.was_running.service) {
                $task = Get-TargetTask
                if (!(Get-ServiceProcess) -and $task.State -ne 'Running') {
                    Start-ScheduledTask -InputObject $task
                }
                Wait-Until {
                    if (!(Get-ServiceProcess)) { return $false }
                    try { Invoke-ServiceApi $targets.health_path 'GET'; return $true } catch { return $false }
                } 60 'Служба не ответила после запуска.'
            }
        }
        default { throw 'Неизвестная операция игрового режима.' }
    }
    [Console]::WriteLine($result)
} catch {
    [Console]::WriteLine($_.Exception.Message)
    exit 1
} finally {
    if ($ownsMutex) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
