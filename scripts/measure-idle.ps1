<#
.SYNOPSIS
    Measures the average CPU usage of an Orrery process over a time window.

.DESCRIPTION
    Samples Process.TotalProcessorTime, waits -Seconds, samples it again and
    computes the average CPU load across all logical processors:

        average (%) = CPU time used / (elapsed wall time x logical processors) x 100

    Exits 0 when the average is below the 1% MVP idle budget and 1 otherwise
    (also when the process is not running), so it can be used as an acceptance
    gate.

.PARAMETER ProcessName
    Process name to measure, with or without the .exe suffix. Default: orrery.

.PARAMETER Seconds
    Length of the measurement window in seconds. Default: 30.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\measure-idle.ps1

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\measure-idle.ps1 -ProcessName orrery -Seconds 10
#>
[CmdletBinding()]
param(
    [string]$ProcessName = 'orrery',
    [ValidateRange(1, 3600)]
    [int]$Seconds = 30
)

# The MVP idle-CPU budget: the average must stay below this percentage.
$MaxPercent = 1.0

function Fail([string]$Message) {
    [Console]::Error.WriteLine("ERROR: $Message")
    exit 1
}

# Get-Process matches the bare process name; accept "orrery.exe" as well.
$name = $ProcessName
if ($name -like '*.exe') {
    $name = $name.Substring(0, $name.Length - 4)
}

$processes = @(Get-Process -Name $name -ErrorAction SilentlyContinue)
if ($processes.Count -eq 0) {
    Fail "Process '$name' is not running. Start Orrery first (for example: orrery.exe) and run this script again."
}

$ids = @($processes | ForEach-Object { $_.Id })
$startTicks = 0L
foreach ($process in $processes) {
    try {
        $startTicks += $process.TotalProcessorTime.Ticks
    }
    catch {
        Fail "Could not read the CPU time of '$name' (PID $($process.Id)): $($_.Exception.Message)"
    }
}

$cores = [Environment]::ProcessorCount
Write-Host ("Measuring '{0}' (PID {1}) for {2} s across {3} logical processor(s)..." -f `
        $name, ($ids -join ', '), $Seconds, $cores)

$stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds $Seconds
$stopwatch.Stop()
$elapsed = $stopwatch.Elapsed.TotalSeconds

# Measure exactly the processes that were running at the start: a restarted
# app would make the difference meaningless.
$processes = @(Get-Process -Name $name -ErrorAction SilentlyContinue)
$endTicks = 0L
foreach ($id in $ids) {
    $process = $processes | Where-Object { $_.Id -eq $id } | Select-Object -First 1
    if (-not $process) {
        Fail "Process '$name' (PID $id) exited during the measurement; nothing was measured."
    }
    try {
        $endTicks += $process.TotalProcessorTime.Ticks
    }
    catch {
        Fail "Could not read the CPU time of '$name' (PID $id): $($_.Exception.Message)"
    }
}

$usedSeconds = ($endTicks - $startTicks) / [TimeSpan]::TicksPerSecond
if ($usedSeconds -lt 0) {
    Fail "The measured CPU time went backwards; the process was probably replaced."
}
$average = ($usedSeconds / ($elapsed * $cores)) * 100

Write-Host ("  CPU time used: {0:N3} s over {1:N1} s wall time" -f $usedSeconds, $elapsed)
Write-Host ("  Average CPU:   {0:N3} %" -f $average)
if ($average -ge $MaxPercent) {
    Fail ("Average CPU {0:N3}% is at or above the {1:N1}% MVP idle budget. FAIL." -f $average, $MaxPercent)
}
Write-Host ("  Below the {0:N1}% MVP idle budget. PASS." -f $MaxPercent)
exit 0
