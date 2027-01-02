param([string]$Exe,[string]$Out)
$ErrorActionPreference='Stop'
# Temporary session animation testing is ONLY for a disposable GitHub-hosted VM.
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows'){
  throw 'This QA runner temporarily changes a session animation preference and is restricted to disposable GitHub-hosted Windows CI; the EXE itself never writes it.'
}
$Exe=(Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out=(Resolve-Path $Out).Path
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class NativeProbe {
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int left,top,right,bottom; }
 [StructLayout(LayoutKind.Sequential)] public struct MONITORINFO {
   public uint cbSize; public RECT monitor, work; public uint flags;
 }
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
 [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out RECT rect);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
 [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
 [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint flags);
 [DllImport("user32.dll",EntryPoint="GetMonitorInfoW")] static extern bool GetMonitorInfo(IntPtr monitor, ref MONITORINFO info);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
 delegate bool EnumProc(IntPtr hwnd, IntPtr unused);
 [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback,IntPtr unused);
 [DllImport("user32.dll",EntryPoint="SystemParametersInfoW")] static extern bool GetSpi(uint action,uint param,out int value,uint flags);
 [DllImport("user32.dll",EntryPoint="SystemParametersInfoW")] static extern bool SetSpi(uint action,uint param,IntPtr value,uint flags);
 public static IntPtr VisibleWindow(int pid) {
   IntPtr best=IntPtr.Zero; long area=0;
   EnumWindows((h,l)=>{
     uint owner;RECT r;
     GetWindowThreadProcessId(h,out owner);
     if(owner==(uint)pid&&IsWindowVisible(h)&&GetClientRect(h,out r)){
       long a=(long)(r.right-r.left)*(r.bottom-r.top);
       if(a>area){best=h;area=a;}
     }
     return true;
   },IntPtr.Zero);
   return best;
 }
 public static int[] Geometry(IntPtr hwnd) {
   IntPtr old=SetThreadDpiAwarenessContext(new IntPtr(-4)); // per-monitor aware v2 on this QA thread only
   try {
     RECT c,o;MONITORINFO m=new MONITORINFO();
     m.cbSize=(uint)Marshal.SizeOf(typeof(MONITORINFO));
     if(!GetClientRect(hwnd,out c)||!GetWindowRect(hwnd,out o)||!GetMonitorInfo(MonitorFromWindow(hwnd,2),ref m))
       throw new InvalidOperationException("GetClientRect/GetWindowRect/GetMonitorInfo failed");
     return new[]{c.right-c.left,c.bottom-c.top,o.left,o.top,o.right,o.bottom,m.work.left,m.work.top,m.work.right,m.work.bottom,(int)GetDpiForWindow(hwnd)};
   } finally {if(old!=IntPtr.Zero)SetThreadDpiAwarenessContext(old);}
 }
 public static bool AnimationEnabled() {
   int value;
   if(!GetSpi(0x1042,0,out value,0))throw new InvalidOperationException("SPI_GETCLIENTAREAANIMATION failed");
   return value!=0;
 }
 public static bool SetAnimationEnabled(bool enabled) {
   // fWinIni=0, no registry persistence and no broadcast; launch a fresh Slint process after readback.
   return SetSpi(0x1043,0,enabled?new IntPtr(1):IntPtr.Zero,0) && AnimationEnabled()==enabled;
 }
}
"@
function Wait-VisibleWindow($p,[int]$timeoutMs=15000){
  $sw=[Diagnostics.Stopwatch]::StartNew()
  while($sw.Elapsed.TotalMilliseconds -lt $timeoutMs){
    $p.Refresh()
    if($p.HasExited){break}
    $hwnd=[NativeProbe]::VisibleWindow($p.Id)
    if($hwnd -ne [IntPtr]::Zero -and $p.Responding){return $hwnd}
    Start-Sleep -Milliseconds 20
  }
  return [IntPtr]::Zero
}
function Geometry-Record($h,[double]$scaleOverride=0){
  $g=[NativeProbe]::Geometry($h)
  $scale=if($scaleOverride -gt 0){$scaleOverride}else{$g[10]/96.0}
  $outerW=$g[4]-$g[2];$outerH=$g[5]-$g[3];$workW=$g[8]-$g[6];$workH=$g[9]-$g[7]
  $fitsMin=820*$scale+($outerW-$g[0]) -le $workW -and 500*$scale+($outerH-$g[1]) -le $workH
  $inside=$g[2] -ge $g[6]-1 -and $g[3] -ge $g[7]-1 -and $g[4] -le $g[8]+1 -and $g[5] -le $g[9]+1
  return [pscustomobject]@{client_rect_pixels=@($g[0],$g[1]);outer_rect=@($g[2],$g[3],$g[4],$g[5]);monitor_work_area=@($g[6],$g[7],$g[8],$g[9]);host_GetDpiForWindow=$g[10];effective_scale=$scale;minimum_layout_can_fit=$fitsMin;outer_inside_work_area=$inside}
}
$env:LOCALAPPDATA=Join-Path $env:RUNNER_TEMP "ChasePaw-Slint-Stage3-Isolated"
New-Item -ItemType Directory -Force $env:LOCALAPPDATA | Out-Null
$results=@()
for($i=1;$i -le 5;$i++){
  $sw=[Diagnostics.Stopwatch]::StartNew()
  $p=Start-Process -FilePath $Exe -PassThru
  $h=Wait-VisibleWindow $p
  $ms=$sw.Elapsed.TotalMilliseconds
  $ready=$h -ne [IntPtr]::Zero
  if(!$ready){
    if(!$p.HasExited){Stop-Process -Id $p.Id -Force}
    $results+= [pscustomobject]@{trial=$i;ready=$false;ms=$ms}
    continue
  }
  $geom=Geometry-Record $h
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
  $results += [pscustomobject]@{trial=$i;ready=$ready;launch_to_responding_hwnd_ms=$ms;geometry=$geom;idle_seconds=$sampleDuration;cpu_delta_seconds=($cpu1-$cpu0);private_bytes_avg=($samples.private_bytes | Measure-Object -Average).Average;private_bytes_max=($samples.private_bytes | Measure-Object -Maximum).Maximum;working_set_avg=($samples.working_set | Measure-Object -Average).Average;core_cpu_percent=100*($cpu1-$cpu0)/$sampleDuration;closed_without_force=$closed}
}
$file=Get-Item $Exe
$report=[ordered]@{ runner=(Get-CimInstance Win32_OperatingSystem).Caption; system=(Get-CimInstance Win32_ComputerSystem).Model; exe=$file.Name; bytes=$file.Length; sha256=(Get-FileHash -Algorithm SHA256 $Exe).Hash; measurement='New process launches, no cold boot; visible nonzero client HWND + Responding gate, not first present; private bytes and working set, idle; CPU normalized to one core'; launches=$results }
$report|ConvertTo-Json -Depth 8|Set-Content -Encoding utf8 (Join-Path $Out 'process-probe.json')
# One normal startup using renderer scale override also exercises the initial workarea fit.
$env:SLINT_SCALE_FACTOR='1.75'
$normal175=Start-Process -FilePath $Exe -PassThru
$fitH=Wait-VisibleWindow $normal175
if($fitH -eq [IntPtr]::Zero){if(!$normal175.HasExited){Stop-Process -Id $normal175.Id -Force};throw 'Fit-probe native window not found'}
$fitGeom=Geometry-Record $fitH 1.75
[ordered]@{meaning='Normal startup with 175% renderer override, host native DPI separately recorded; not a physical DPI switch';geometry=$fitGeom}|ConvertTo-Json -Depth 6|Set-Content -Encoding utf8 (Join-Path $Out 'normal-fit175-SIMULATED.json')
[void]$normal175.CloseMainWindow()
if(!$normal175.WaitForExit(3000)){Stop-Process -Id $normal175.Id -Force;throw 'Fit-probe window close failed'}
Remove-Item Env:SLINT_SCALE_FACTOR -ErrorAction SilentlyContinue
$failed=$false
$originalAnimation=[NativeProbe]::AnimationEnabled()
$motionRecords=@()
try {
  foreach($motion in @('enabled','reduced')){
    $desired=$motion -eq 'enabled'
    $actualAfterSet=[NativeProbe]::SetAnimationEnabled($desired)
    $motionRecords += [pscustomobject]@{mode=$motion;desired=$desired;set_and_readback_verified=$actualAfterSet}
    if(!$actualAfterSet){$failed=$true;Write-Warning "Disposable session animation setting unavailable: $motion";continue}
    $env:CHASEPAW_QA_EXPECT_MOTION=$motion
    $scales=if($motion -eq 'reduced'){@('1.0','1.75','2.0')}else{@('1.0','1.75')}
    foreach($scale in $scales){
      $scaleName=if($scale -eq '1.0'){'render100'}elseif($scale -eq '1.75'){'render175-SIMULATED'}else{'render200-SIMULATED'}
      $scene=Join-Path $Out ("motion-$motion/"+$scaleName)
      New-Item -ItemType Directory -Force $scene|Out-Null
      $env:SLINT_SCALE_FACTOR=$scale
      $q=Start-Process -FilePath $Exe -ArgumentList @('--qa',"`"$scene`"") -PassThru
      $qh=Wait-VisibleWindow $q 12000
      $geom=if($qh -ne [IntPtr]::Zero){Geometry-Record $qh ([double]$scale)}else{$null}
      [ordered]@{slint_scale_override=$scale;host_geometry=$geom;meaning='Renderer-scale override. This is not a physical monitor DPI change; fixed readback canvas intentionally may exceed physical work area.';motion_mode=$motion}|ConvertTo-Json -Depth 8|Set-Content -Encoding utf8 (Join-Path $scene 'dpi-manifest.json')
      if(!$q.WaitForExit(150000)){Stop-Process -Id $q.Id -Force; $failed=$true;Write-Warning "Scene $scale timed out";continue}
      if(Test-Path (Join-Path $scene 'probe.txt')){Get-Content (Join-Path $scene 'probe.txt')}
      if($q.ExitCode -ne 0 -or !$geom){$failed=$true;Write-Warning "Scene $($motion) $($scale): exit $($q.ExitCode)"}
    }
  }
} finally {
  $restored=[NativeProbe]::SetAnimationEnabled($originalAnimation)
  [ordered]@{scope='Disposable hosted Windows CI session only; no persistent registry update';original=$originalAnimation;trials=$motionRecords;restored=$restored;final_readback=[NativeProbe]::AnimationEnabled()}|ConvertTo-Json -Depth 6|Set-Content -Encoding utf8 (Join-Path $Out 'temporary-animation-preference.json')
  Remove-Item Env:SLINT_SCALE_FACTOR -ErrorAction SilentlyContinue
  Remove-Item Env:CHASEPAW_QA_EXPECT_MOTION -ErrorAction SilentlyContinue
  if(!$restored){throw 'Hosted CI session animation preference did not restore'}
}
if($fitGeom.minimum_layout_can_fit -and !$fitGeom.outer_inside_work_area){$failed=$true;Write-Warning '175 render-scale normal startup exceeded workarea although minimum can fit'}
if(($results|Where-Object { -not $_.ready -or -not $_.closed_without_force -or ($_.geometry.minimum_layout_can_fit -and -not $_.geometry.outer_inside_work_area) }).Count -gt 0){throw 'Startup / close / fit process probe failed'}
if($failed){throw 'One or more native scene probes failed'}
