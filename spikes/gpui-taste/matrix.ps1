# Run after cargo build --locked --release. On one display, target only this HWND.
param([string]$Exe = '.\target\release\gpui-taste.exe', [int]$MonitorDpi = 144,
      [string]$Out = '.\captures')
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($dpi in 96,120,144,168,192) {
    $flags = '--bench'
    if ($dpi -ne $MonitorDpi) { $flags += " --dpi-message=$dpi" }
    $log = "$Out\dpi-$dpi.txt"
    $p = Start-Process $Exe -ArgumentList $flags -PassThru -RedirectStandardOutput $log -RedirectStandardError "$Out\dpi-$dpi.err"
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(20)
        while (!(Select-String -Path $log -Pattern '^sample=1 ' -Quiet)) {
            if ($p.HasExited -or [DateTime]::UtcNow -gt $deadline) { throw "No completed series: $log" }
            Start-Sleep -Milliseconds 200
        }
        & "$PSScriptRoot\probe.ps1" -ProcessId $p.Id -Png "$Out\dpi-$dpi.png"
    } finally {
        if (!$p.HasExited) { [void]$p.CloseMainWindow(); if (!$p.WaitForExit(2000)) { $p.Kill() } }
    }
}
