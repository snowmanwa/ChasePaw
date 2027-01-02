param(
 [Parameter(Mandatory=$true)][string]$Exe,
 [Parameter(Mandatory=$true)][string]$Out,
 [ValidateRange(8,60)][int]$Seconds=12
)
$ErrorActionPreference='Stop'
# Independent QA-only normal-entry smoke, deliberately restricted to disposable hosted CI.
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows' -or (Get-CimInstance Win32_OperatingSystem).ProductType -ne 3){throw 'Run only in a disposable hosted Windows CI guest'}
$Exe=(Resolve-Path -LiteralPath $Exe).Path
$Out=(New-Item -Type Directory -Force $Out).FullName
$local=(New-Item -Type Directory -Force "$Out/isolated-localappdata").FullName
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class SlintPerfOwnWindow {
 [StructLayout(LayoutKind.Sequential)] public struct RECT{ public int left,top,right,bottom; }
 public delegate bool EnumProc(IntPtr hwnd,IntPtr arg);
 [DllImport("user32")] static extern bool EnumWindows(EnumProc proc,IntPtr arg);
 [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
 [DllImport("user32")] static extern bool IsWindowVisible(IntPtr hwnd);
 [DllImport("user32")] static extern bool GetClientRect(IntPtr hwnd,out RECT rect);
 [DllImport("user32")] static extern bool GetWindowRect(IntPtr hwnd,out RECT rect);
 [DllImport("user32")] public static extern uint GetDpiForWindow(IntPtr hwnd);
 [DllImport("user32")] static extern bool SetWindowPos(IntPtr hwnd,IntPtr next,int x,int y,int w,int h,uint flags);
 [DllImport("user32",EntryPoint="PostMessageW")] static extern bool PostMessage(IntPtr hwnd,uint m,UIntPtr w,IntPtr l);
 [DllImport("user32")] static extern bool PrintWindow(IntPtr hwnd,IntPtr dc,uint flags);
 [DllImport("user32")] static extern IntPtr GetDC(IntPtr hwnd);
 [DllImport("user32")] static extern int ReleaseDC(IntPtr hwnd,IntPtr dc);
 [DllImport("gdi32")] static extern bool BitBlt(IntPtr dst,int x,int y,int cx,int cy,IntPtr src,int sx,int sy,uint rop);
 [DllImport("user32",EntryPoint="SystemParametersInfoW")] static extern bool SystemParametersInfo(uint a,uint b,out int p,uint f);
 public static bool AnimationsEnabled(){int v;if(!SystemParametersInfo(0x1042,0,out v,0))throw new InvalidOperationException("SPI_GETCLIENTAREAANIMATION failed");return v!=0;}
 public static IntPtr Visible(int pid){
  IntPtr result=IntPtr.Zero;long largest=0;
  EnumWindows(delegate(IntPtr h,IntPtr a){uint p;RECT r;GetWindowThreadProcessId(h,out p);
   if(p==(uint)pid&&IsWindowVisible(h)&&GetClientRect(h,out r)){long area=(long)(r.right-r.left)*(r.bottom-r.top);if(area>largest){largest=area;result=h;}}
   return true;},IntPtr.Zero);return result;
 }
 public static int[] Client(IntPtr h){
  RECT r;if(!GetClientRect(h,out r))throw new InvalidOperationException("GetClientRect failed");
  return new int[]{r.right-r.left,r.bottom-r.top};
 }
 public static bool ResizeClient(IntPtr h,int w,int k){
  RECT c,r;if(!GetClientRect(h,out c)||!GetWindowRect(h,out r))return false;
  return SetWindowPos(h,IntPtr.Zero,0,0,w+(r.right-r.left)-(c.right-c.left),k+(r.bottom-r.top)-(c.bottom-c.top),0x16);
 }
 static IntPtr PackedPoint(int x,int y){return new IntPtr(unchecked((int)((uint)(ushort)x|((uint)(ushort)y<<16))));}
 public static bool Move(IntPtr h,int x,int y){return PostMessage(h,0x200,UIntPtr.Zero,PackedPoint(x,y));}
 public static bool Button(IntPtr h,int x,int y,bool down){return PostMessage(h,down?0x201u:0x202u,down?new UIntPtr(1u):UIntPtr.Zero,PackedPoint(x,y));}
 public static bool Close(IntPtr h){return PostMessage(h,0x10,UIntPtr.Zero,IntPtr.Zero);}
 public static bool PrintOwnClient(IntPtr hwnd,IntPtr dc){return PrintWindow(hwnd,dc,3);}
 public static bool CopyOwnClient(IntPtr hwnd,IntPtr dc,int w,int h){
  IntPtr source=GetDC(hwnd);if(source==IntPtr.Zero)return false;
  try{return BitBlt(dc,0,0,w,h,source,0,0,0xCC0020);}finally{ReleaseDC(hwnd,source);}
 }
}
'@
$si=[Diagnostics.ProcessStartInfo]::new()
$si.FileName=$Exe;$si.UseShellExecute=$false;$si.WorkingDirectory=$Out
$si.Environment['LOCALAPPDATA']=$local
# Use controlled renderer 100 only; physically measured Win32 DPI recorded separately.
$si.Environment['SLINT_SCALE_FACTOR']='1.0'
$p=[Diagnostics.Process]::Start($si)
$procStart=[Diagnostics.Stopwatch]::StartNew()
$states=@();$captures=@()
try{
 $hwnd=[IntPtr]::Zero
 while($hwnd -eq [IntPtr]::Zero -and !$p.HasExited -and $procStart.Elapsed.TotalSeconds -lt 20){
  $p.Refresh();$h=[SlintPerfOwnWindow]::Visible($p.Id);if($h -ne [IntPtr]::Zero -and $p.Responding){$hwnd=$h};Start-Sleep -Milliseconds 50
 }
 if($hwnd -eq [IntPtr]::Zero){throw 'normal-entry visible responding HWND missing'}
 $hostDpi=[SlintPerfOwnWindow]::GetDpiForWindow($hwnd)
 if(![SlintPerfOwnWindow]::ResizeClient($hwnd,840,500)){throw 'compact native client resize failed'}
 Start-Sleep -Seconds 2
 $sz=[SlintPerfOwnWindow]::Client($hwnd)
 if([math]::Abs($sz[0]-840) -gt 3 -or [math]::Abs($sz[1]-500) -gt 3){throw "unexpected physical client: $($sz -join 'x')"}
 $W=[double]$sz[0];$H=[double]$sz[1]
 $animationEnabled=[SlintPerfOwnWindow]::AnimationsEnabled()
 function Click([double]$x,[double]$y){
  if(![SlintPerfOwnWindow]::Move($hwnd,[int]$x,[int]$y)){throw 'own WM_MOUSEMOVE failed'}
  Start-Sleep -Milliseconds 25
  if(![SlintPerfOwnWindow]::Button($hwnd,[int]$x,[int]$y,$true)){throw 'own WM_LBUTTONDOWN failed'}
  Start-Sleep -Milliseconds 25
  if(![SlintPerfOwnWindow]::Button($hwnd,[int]$x,[int]$y,$false)){throw 'own WM_LBUTTONUP failed'}
 }
 function Nav([int]$page){$nav=[math]::Min(560,$W-350);Click (($W-$nav)/2+($page+.5)*$nav/4) 34;Start-Sleep -Milliseconds 750}
 # Source compact 4-col geometry, fixed 840 DIP width. Allow 20 px scrollbar margin.
 # Scene evidence must be manually verified from captures, never assume native coordinate post succeeded.
 function Role([int]$role){
  $panel=$W-254-20-9-15;$cw=($panel-28-24)/4
  Click (254+14+($role%4)*($cw+8)+$cw/2) (86+150+[math]::Floor($role/4)*88+40)
  Start-Sleep -Milliseconds 900
 }
 function Nonblank([Drawing.Bitmap]$b){
  $first=$b.GetPixel(0,0).ToArgb();$changed=0
  for($y=0;$y -lt $b.Height;$y+=15){for($x=0;$x -lt $b.Width;$x+=15){
   if($b.GetPixel($x,$y).ToArgb() -ne $first){$changed++;if($changed -ge 20){return $true}}
  }}
  return $false
 }
 function Snap([string]$label,[bool]$roi=$false){
  $file=Join-Path $Out "$label.png";$size=[SlintPerfOwnWindow]::Client($hwnd)
  $b=[Drawing.Bitmap]::new($size[0],$size[1],[Drawing.Imaging.PixelFormat]::Format32bppRgb)
  try{
   $g=[Drawing.Graphics]::FromImage($b)
   try{$dc=$g.GetHdc();try{$ok=[SlintPerfOwnWindow]::PrintOwnClient($hwnd,$dc)}finally{$g.ReleaseHdc($dc)}}finally{$g.Dispose()}
   $kind='PrintWindow own client'
   if(!$ok -or !(Nonblank $b)){
    $g=[Drawing.Graphics]::FromImage($b)
    try{$dc=$g.GetHdc();try{$ok=[SlintPerfOwnWindow]::CopyOwnClient($hwnd,$dc,$size[0],$size[1])}finally{$g.ReleaseHdc($dc)}}finally{$g.Dispose()}
    $kind='BitBlt own client DC'
   }
   if(!$ok -or !(Nonblank $b)){throw 'own client capture blank/unavailable; no scene attribution'}
   $b.Save($file,[Drawing.Imaging.ImageFormat]::Png)
   $hash=''
   if($roi){
    $region=[Drawing.Rectangle]::new(180,173,32,32)
    $crop=$b.Clone($region,[Drawing.Imaging.PixelFormat]::Format32bppRgb)
    try{$mem=[IO.MemoryStream]::new();try{$crop.Save($mem,[Drawing.Imaging.ImageFormat]::Png);$mem.Position=0;$hash=(Get-FileHash -InputStream $mem).Hash}finally{$mem.Dispose()}}finally{$crop.Dispose()}
   }
   $script:captures += [pscustomobject]@{scene=$label;method=$kind;cursor_roi_sha256=$hash;image=(Split-Path $file -Leaf)}
   return $hash
  } finally {$b.Dispose()}
 }
 function Measure-State([string]$label){
  $p.Refresh();if($p.HasExited){throw 'normal app exited unexpectedly'}
  $cpu=$p.TotalProcessorTime.TotalSeconds
  $sw=[Diagnostics.Stopwatch]::StartNew();$samples=@()
  while($sw.Elapsed.TotalSeconds -lt $Seconds){
   $p.Refresh();if($p.HasExited){throw 'normal app exited unexpectedly'}
   $samples += [pscustomobject]@{elapsed_s=$sw.Elapsed.TotalSeconds;private_bytes=$p.PrivateMemorySize64;working_set_bytes=$p.WorkingSet64;threads=$p.Threads.Count;cpu_seconds=$p.TotalProcessorTime.TotalSeconds}
   Start-Sleep -Milliseconds 250
  }
  $p.Refresh();$wall=$sw.Elapsed.TotalSeconds
  $samples|Export-Csv -NoTypeInformation "$Out/$label-samples.csv"
  $script:states += [pscustomobject]@{scene=$label;seconds=$wall;samples=$samples.Count;private_mean=($samples.private_bytes|Measure-Object -Average).Average;private_max=($samples.private_bytes|Measure-Object -Maximum).Maximum;working_set_mean=($samples.working_set_bytes|Measure-Object -Average).Average;core_cpu_percent=100*($p.TotalProcessorTime.TotalSeconds-$cpu)/$wall}
 }
 [void](Snap '01-appearance');Measure-State 'appearance-first'
 Nav 1;Role 0
 $s0=Snap '02-pointer-normal-a' $true;Start-Sleep -Milliseconds 200;$s1=Snap '02-pointer-normal-b' $true
 if($s0 -ne $s1){throw 'static pointer ROI changed unexpectedly; confirm normal role and capture'}
 Measure-State 'pointer-normal'
 Role 2
 $hashes=@();for($j=0;$j -lt 5;$j++){$hashes+=Snap "03-pointer-busy-$j" $true;Start-Sleep -Milliseconds 155}
 $unique=@($hashes|Select-Object -Unique).Count
 if($animationEnabled -and $unique -lt 2){throw 'Busy animation not observable in own-client captures; do not attribute CPU to Busy'}
 if(!$animationEnabled -and $unique -ne 1){throw 'reduced-motion Busy ROI changed'}
 Measure-State 'pointer-busy'
 Role 0;[void](Snap '04-pointer-normal-return');Measure-State 'pointer-normal-return'
 Nav 2;[void](Snap '05-interaction');Measure-State 'interaction'
 Nav 0;[void](Snap '06-appearance-return');Measure-State 'appearance-return'
 if($script:states.Count -ne 6 -or @($script:states|Where-Object {$_.samples -lt [math]::Floor($Seconds/0.5) -or $_.seconds -lt $Seconds}).Count -ne 0){throw 'incomplete normal workload measurements'}
 foreach($state in $script:states){if(!(Test-Path -LiteralPath "$Out/$($state.scene)-samples.csv")){throw "missing raw samples for $($state.scene)"}}
 if(![SlintPerfOwnWindow]::Close($hwnd) -or !$p.WaitForExit(5000)){throw 'normal window did not close'}
 [ordered]@{meaning='Normal-entry own-HWND native mouse messages; captures of own window only, readback/BitBlt not DWM present. Inspect captures to confirm selected pages and roles. No production pet, no system cursor install, no pref writes, no physical input.';host=(Get-CimInstance Win32_OperatingSystem).Caption;host_GetDpiForWindow=$hostDpi;renderer_scale_override='1.0';physical_client=$sz;system_animations_enabled=$animationEnabled;busy_roi_distinct=$unique;exe_sha256=(Get-FileHash $Exe).Hash;states=$states;captures=$captures;closed_without_force=$true}|ConvertTo-Json -Depth 6|Set-Content -Encoding utf8 "$Out/normal-pointer-workload.json"
} finally {
 if(!$p.HasExited){$p.Kill();[void]$p.WaitForExit(5000)}
}

