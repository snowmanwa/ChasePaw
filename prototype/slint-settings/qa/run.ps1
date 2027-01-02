param([string]$Exe,[string]$Out)
$ErrorActionPreference='Stop'
$Exe=(Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out=(Resolve-Path $Out).Path
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class NativeDpi {
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int left,top,right,bottom; }
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out RECT rect);
}
"@
$results=@()

for($i=1;$i -le 5;$i++){
  $sw=[Diagnostics.Stopwatch]::StartNew()
  $p=Start-Process -FilePath $Exe -PassThru
  $ready=$false
  while($sw.Elapsed.TotalSeconds -lt 15){
    Start-Sleep -Milliseconds 20
    $p.Refresh()
    if($p.HasExited){break}
    if($p.MainWindowHandle -ne [IntPtr]::Zero -and [NativeDpi]::IsWindowVisible($p.MainWindowHandle) -and $p.Responding){$ready=$true;break}
  }
  $ms=$sw.Elapsed.TotalMilliseconds
  $dpi=if($ready){[NativeDpi]::GetDpiForWindow($p.MainWindowHandle)}else{0}
  if(!$ready){
    if(!$p.HasExited){Stop-Process -Id $p.Id -Force}
    $results+= [pscustomobject]@{trial=$i;ready=$false;ms=$ms}
    continue
  }
  $samples=@()
  $p.Refresh();$cpu0=$p.TotalProcessorTime.TotalSeconds
  $idleTimer=[Diagnostics.Stopwatch]::StartNew()
  $seconds=if($i -eq 5){20}else{3}
  while($idleTimer.Elapsed.TotalSeconds -lt $seconds){
    $p.Refresh()
    if($p.HasExited){break}
    $samples += [pscustomobject]@{s=$idleTimer.Elapsed.TotalSeconds;private_bytes=$p.PrivateMemorySize64;working_set=$p.WorkingSet64;peak_working_set=$p.PeakWorkingSet64;threads=$p.Threads.Count}
    Start-Sleep -Milliseconds 200
  }
  $p.Refresh();$cpu1=$p.TotalProcessorTime.TotalSeconds
  $sampleDuration=$idleTimer.Elapsed.TotalSeconds
  $idleTimer.Stop()
  $closed=$false
  if(!$p.HasExited){
    [void]$p.CloseMainWindow()
    $closed=$p.WaitForExit(3000)
    if(!$closed){Stop-Process -Id $p.Id -Force}
  }
  $samples | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $Out ("idle-{0}.json" -f $i))
  $results += [pscustomobject]@{trial=$i;ready=$ready;launch_to_responding_hwnd_ms=$ms;host_dpi=$dpi;idle_seconds=$sampleDuration;cpu_delta_seconds=($cpu1-$cpu0);private_bytes_avg=($samples.private_bytes | Measure-Object -Average).Average;private_bytes_max=($samples.private_bytes | Measure-Object -Maximum).Maximum;working_set_avg=($samples.working_set | Measure-Object -Average).Average;core_cpu_percent=100*($cpu1-$cpu0)/$sampleDuration;closed_without_force=$closed}
}
$file=Get-Item $Exe
$report=[ordered]@{ runner=(Get-CimInstance Win32_OperatingSystem).Caption; system=(Get-CimInstance Win32_ComputerSystem).Model; exe=$file.Name; bytes=$file.Length; sha256=(Get-FileHash -Algorithm SHA256 $Exe).Hash; measurement='New process launches, no cold boot; HWND + Responding gate (not first present); private bytes and working set, idle; CPU normalized to one core'; launches=$results }
$report|ConvertTo-Json -Depth 6|Set-Content -Encoding utf8 (Join-Path $Out 'process-probe.json')
$failed=$false
foreach($scale in @('1.0','1.75')){
  $scaleName=if($scale -eq '1.0'){'render100'}else{'render175-SIMULATED'}
  $scene=Join-Path $Out $scaleName
  New-Item -ItemType Directory -Force $scene|Out-Null
  $env:SLINT_SCALE_FACTOR=$scale
  $q=Start-Process -FilePath $Exe -ArgumentList @('--qa',"`"$scene`"") -PassThru
  $dpi=0;$clientW=0;$clientH=0;$sw=[Diagnostics.Stopwatch]::StartNew()
  while($sw.Elapsed.TotalSeconds -lt 12){
    $q.Refresh()
    if($q.HasExited){break}
    if($q.MainWindowHandle -ne [IntPtr]::Zero -and [NativeDpi]::IsWindowVisible($q.MainWindowHandle)){
      $dpi=[NativeDpi]::GetDpiForWindow($q.MainWindowHandle)
      $rect=New-Object NativeDpi+RECT
      if([NativeDpi]::GetClientRect($q.MainWindowHandle,[ref]$rect)){$clientW=$rect.right-$rect.left;$clientH=$rect.bottom-$rect.top}
      break
    }
    Start-Sleep -Milliseconds 25
  }
  [ordered]@{slint_scale_override=$scale;host_GetDpiForWindow=$dpi;host_client_rect_pixels=@($clientW,$clientH);meaning="Renderer-scale override. This is not a physical monitor DPI change.";window_handle_observed=($dpi -gt 0)}|ConvertTo-Json|Set-Content -Encoding utf8 (Join-Path $scene 'dpi-manifest.json')
  if(!$q.WaitForExit(45000)){Stop-Process -Id $q.Id -Force; $failed=$true;Write-Warning "Scene $scale timed out";continue}
  if(Test-Path (Join-Path $scene 'probe.txt')){Get-Content (Join-Path $scene 'probe.txt')}
  if($q.ExitCode -ne 0 -or $dpi -eq 0){$failed=$true;Write-Warning "Scene $($scale): exit $($q.ExitCode), dpi $dpi"}
}
Remove-Item Env:SLINT_SCALE_FACTOR -ErrorAction SilentlyContinue
if($failed){throw 'One or more native scene probes failed'}
if(($results|Where-Object { -not $_.ready -or -not $_.closed_without_force }).Count -gt 0){throw 'Startup / close process probe failed'}
