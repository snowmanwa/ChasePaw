param([Parameter(Mandatory=$true)][string]$EditorExe,[Parameter(Mandatory=$true)][string]$CoreExe,[Parameter(Mandatory=$true)][string]$Out)
$ErrorActionPreference='Stop'
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows' -or (Get-CimInstance Win32_OperatingSystem).ProductType -ne 3){throw 'Only disposable hosted Windows CI guest'}
$EditorExe=(Resolve-Path $EditorExe).Path;$CoreExe=(Resolve-Path $CoreExe).Path
if((Get-FileHash $CoreExe).Hash.ToLowerInvariant() -ne 'fa625ed12fc348d4f3269bd74fd7fba4e5d7e62089d6fda60382c71e535cc393'){throw 'Actual published v1.4.1 x64 identity mismatch'}
$Out=(New-Item -ItemType Directory -Force $Out).FullName
$root=(New-Item -ItemType Directory "$env:RUNNER_TEMP/slint3-native-ui-$env:GITHUB_RUN_ID-$env:GITHUB_RUN_ATTEMPT").FullName
$base=(New-Item -ItemType Directory "$root/CatCursorPure").FullName
$file="$base/preferences.txt"
$journal=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'CatCursorPure/cursor-theme-recovery-v2.bin'
if(Test-Path -LiteralPath $journal){throw 'Unexpected real host cursor recovery journal present; refuse actual core launch'}
function CursorSnapshot {
 $k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Control Panel\Cursors',$false)
 if($null -eq $k){throw 'hosted cursor scheme unavailable'}
 try{@($k.GetValueNames()|Sort-Object|ForEach-Object{[ordered]@{name=$_;kind=$k.GetValueKind($_).ToString();value=$k.GetValue($_,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)}})|ConvertTo-Json -Depth 5 -Compress}finally{$k.Dispose()}
}
$cursorBefore=CursorSnapshot
$cursorBefore|Set-Content -Encoding utf8NoBOM "$Out/cursors-before.json"
function StartupSnapshot {
 $k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run',$false)
 $v=$null;$kind=$null
 if($k){try{if($k.GetValueNames() -contains 'CatCursorPure'){$kind=$k.GetValueKind('CatCursorPure').ToString();$v=$k.GetValue('CatCursorPure',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)}}finally{$k.Dispose()}}
 $startupFolder=[Environment]::GetFolderPath('Startup')
 $linkHash=if([string]::IsNullOrEmpty($startupFolder)){'unavailable'}else{$link=Join-Path $startupFolder 'CatCursorPure.lnk';if(Test-Path -LiteralPath $link){(Get-FileHash -LiteralPath $link).Hash}else{$null}}
 [ordered]@{legacy_kind=$kind;legacy_value=$v;owned_shortcut_hash=$linkHash}|ConvertTo-Json -Compress
}
$startupBefore=StartupSnapshot
$startupBefore|Set-Content -Encoding utf8NoBOM "$Out/startup-before.json"
$seed="black`r`n78`r`n1`r`nopacity=100`r`npointer=1`r`nupdates=0`r`nupdates_schema=1`r`nrate=auto`r`nsounds=0`r`nautoquiet=0`r`nbaked=0`r`nchasepaw_cache_on_demand=0`r`nchasepaw_cursor_theme=0`r`nlanguage=zh-Hans`r`nfuture_ui=真实保留`r`n"
[IO.File]::WriteAllText($file,$seed,[Text.UTF8Encoding]::new($false))
$markerDir=(New-Item -Type Directory "$base/frame-cache-v3").FullName
$marker="$markerDir/cat-0-3900.ccrp";[IO.File]::WriteAllText($marker,'recognized schema marker - offline UI must not clear')
$markerHash=(Get-FileHash $marker).Hash
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Stage3OwnNative {
 [StructLayout(LayoutKind.Sequential)] struct RECT {public int left,top,right,bottom;}
 [StructLayout(LayoutKind.Sequential)] struct POINT {public int x,y;}
 public delegate bool EnumProc(IntPtr hwnd,IntPtr arg);
 [DllImport("user32")] static extern bool EnumWindows(EnumProc proc,IntPtr arg);
 [DllImport("user32")] static extern bool IsWindowVisible(IntPtr hwnd);
 [DllImport("user32")] public static extern bool IsWindow(IntPtr hwnd);
 [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
 [DllImport("user32")] static extern bool GetClientRect(IntPtr hwnd,out RECT rect);
 [DllImport("user32")] static extern bool GetWindowRect(IntPtr hwnd,out RECT rect);
 [DllImport("user32",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd,StringBuilder text,int n);
 [DllImport("user32",EntryPoint="GetWindowLongPtrW")] static extern IntPtr GetWindowLongPtr(IntPtr hwnd,int key);
 [DllImport("user32")] public static extern uint GetDpiForWindow(IntPtr hwnd);
 [DllImport("user32")] static extern bool SetWindowPos(IntPtr hwnd,IntPtr next,int x,int y,int w,int h,uint flags);
 [DllImport("user32")] static extern bool ClientToScreen(IntPtr hwnd,ref POINT p);
 [DllImport("user32",EntryPoint="PostMessageW")] static extern bool PostMessage(IntPtr hwnd,uint m,UIntPtr wp,IntPtr lp);
 [DllImport("user32")] static extern bool PrintWindow(IntPtr hwnd,IntPtr dc,uint flags);
 [DllImport("user32")] static extern IntPtr GetDC(IntPtr hwnd);
 [DllImport("user32")] static extern int ReleaseDC(IntPtr hwnd,IntPtr dc);
 [DllImport("gdi32")] static extern bool BitBlt(IntPtr dst,int x,int y,int cx,int cy,IntPtr src,int sx,int sy,uint rop);
 public static bool Own(IntPtr h,int pid){uint p;return IsWindow(h)&&GetWindowThreadProcessId(h,out p)!=0&&p==(uint)pid;}
 public static IntPtr Window(int pid,bool core){
  IntPtr result=IntPtr.Zero;long largest=0;int candidates=0;
  EnumWindows(delegate(IntPtr h,IntPtr a){
   if(!Own(h,pid))return true;
   if(core){
    StringBuilder name=new StringBuilder(256);GetClassName(h,name,name.Capacity);
    if(name.ToString()=="CatCursorRust.Native.v1"&&(GetWindowLongPtr(h,-20).ToInt64()&0x80000)==0){result=h;candidates++;}
   }else{
    RECT r;if(IsWindowVisible(h)&&GetClientRect(h,out r)){long area=(long)(r.right-r.left)*(r.bottom-r.top);if(area>largest){largest=area;result=h;}}
   }
   return true;
  },IntPtr.Zero);
  return core&&candidates!=1?IntPtr.Zero:result;
 }
 public static int[] Client(IntPtr h){RECT r;if(!GetClientRect(h,out r))throw new InvalidOperationException("client rect failed");return new int[]{r.right-r.left,r.bottom-r.top};}
 public static bool Resize(IntPtr h,int w,int k){RECT c,r;if(!GetClientRect(h,out c)||!GetWindowRect(h,out r))return false;return SetWindowPos(h,IntPtr.Zero,0,0,w+(r.right-r.left)-(c.right-c.left),k+(r.bottom-r.top)-(c.bottom-c.top),0x16);}
 static IntPtr Pack(int x,int y){return new IntPtr(unchecked((int)((uint)(ushort)x|((uint)(ushort)y<<16))));}
 public static bool Move(IntPtr h,int x,int y,bool held){return PostMessage(h,0x200,held?new UIntPtr(1u):UIntPtr.Zero,Pack(x,y));}
 public static bool Button(IntPtr h,int x,int y,bool down){return PostMessage(h,down?0x201u:0x202u,down?new UIntPtr(1u):UIntPtr.Zero,Pack(x,y));}
 public static bool Wheel(IntPtr h,int x,int y,int delta){POINT p=new POINT{x=x,y=y};return ClientToScreen(h,ref p)&&PostMessage(h,0x20A,new UIntPtr((uint)(ushort)delta<<16),Pack(p.x,p.y));}
 public static bool Key(IntPtr h,uint vk,uint scan,bool extended,bool down){
  uint bits=1u|(scan<<16)|(extended?0x1000000u:0)|(down?0:0xc0000000u);
  return PostMessage(h,down?0x100u:0x101u,new UIntPtr(vk),new IntPtr(unchecked((int)bits)));
 }
 public static bool Close(IntPtr h,int pid){return Own(h,pid)&&PostMessage(h,0x10,UIntPtr.Zero,IntPtr.Zero);}
 public static bool Print(IntPtr h,IntPtr dc){return PrintWindow(h,dc,3);}
 public static bool Copy(IntPtr h,IntPtr dc,int w,int k){IntPtr src=GetDC(h);if(src==IntPtr.Zero)return false;try{return BitBlt(dc,0,0,w,k,src,0,0,0xCC0020);}finally{ReleaseDC(h,src);}}
}
'@
function Stamp{ $i=Get-Item -LiteralPath $file;[pscustomobject]@{sha=(Get-FileHash $file).Hash;bytes=$i.Length;mtime=$i.LastWriteTimeUtc.Ticks} }
function Same($a,$b,[string]$label){if($a.sha -ne $b.sha -or $a.bytes -ne $b.bytes -or $a.mtime -ne $b.mtime){throw "Unexpected prefs mutation: $label"}}
function Pref([string]$key){
 $s=[IO.File]::ReadAllText($file);$m=[regex]::Matches($s,'(?<!\S)'+[regex]::Escape($key)+'=([^\s]+)')
 if(!$m.Count){return ''}
 return $m[$m.Count-1].Groups[1].Value
}
function Pos([int]$index){return ([IO.File]::ReadAllText($file).TrimStart([char]0xfeff).Trim() -split '\s+')[$index]}
$rows=@()
function Mark([string]$name){$s=Stamp;$script:rows += [pscustomobject]@{phase=$name;sha=$s.sha;bytes=$s.bytes;mtime=$s.mtime;coat=(Pos 0);size=(Pos 1);opacity=(Pref 'opacity');pointer=(Pref 'pointer');enhanced=(Pref 'enhanced_interaction');rate=(Pref 'rate');baked=(Pref 'baked');demand=(Pref 'chasepaw_cache_on_demand');theme=(Pref 'chasepaw_cursor_theme')};$script:rows |Export-Csv -NoTypeInformation "$Out/state.csv"}
function Start-Own([string]$exe,[bool]$core){
 $si=[Diagnostics.ProcessStartInfo]::new();$si.FileName=$exe;$si.UseShellExecute=$false;$si.WorkingDirectory=$root;$si.Environment['LOCALAPPDATA']=$root;$si.Environment['SLINT_SCALE_FACTOR']='1.0'
 $p=[Diagnostics.Process]::Start($si);$watch=[Diagnostics.Stopwatch]::StartNew()
 try{
  while(!$p.HasExited -and $watch.Elapsed.TotalSeconds -lt 25){
   $h=[Stage3OwnNative]::Window($p.Id,$core)
   if($h -ne [IntPtr]::Zero){
    if(!$core){if(![Stage3OwnNative]::Resize($h,840,500)){throw 'normal editor resize failed'};Start-Sleep -Seconds 2;$s=[Stage3OwnNative]::Client($h);if([math]::Abs($s[0]-840) -gt 3 -or [math]::Abs($s[1]-500) -gt 3){throw 'unexpected compact editor size'}}
    return [pscustomobject]@{p=$p;h=$h;core=$core}
   }
   Start-Sleep -Milliseconds 50
  };throw "own native window missing"
 }catch{if(!$p.HasExited){$p.Kill();[void]$p.WaitForExit(5000)};throw}
}
function Close-Own($a){
 try{if(![Stage3OwnNative]::Close($a.h,$a.p.Id) -or !$a.p.WaitForExit(12000)){throw 'actual own window did not close normally'};if($a.p.ExitCode -ne 0){throw "own process returned $($a.p.ExitCode)"}}
 finally{if(!$a.p.HasExited){$a.p.Kill();[void]$a.p.WaitForExit(5000)}}
}
function Nonblank([Drawing.Bitmap]$b){
 $first=$b.GetPixel(0,0).ToArgb();$n=0
 for($y=0;$y -lt $b.Height;$y+=20){for($x=0;$x -lt $b.Width;$x+=20){if($b.GetPixel($x,$y).ToArgb() -ne $first){$n++;if($n -ge 20){return $true}}}}
 return $false
}
function Snap($a,[string]$label,[int[]]$roi=$null){
 $s=[Stage3OwnNative]::Client($a.h);$b=[Drawing.Bitmap]::new($s[0],$s[1],[Drawing.Imaging.PixelFormat]::Format32bppRgb)
 try{
  $g=[Drawing.Graphics]::FromImage($b)
  try{$dc=$g.GetHdc();try{$ok=[Stage3OwnNative]::Print($a.h,$dc)}finally{$g.ReleaseHdc($dc)}}finally{$g.Dispose()}
  if(!$ok -or !(Nonblank $b)){
   $g=[Drawing.Graphics]::FromImage($b)
   try{$dc=$g.GetHdc();try{$ok=[Stage3OwnNative]::Copy($a.h,$dc,$s[0],$s[1])}finally{$g.ReleaseHdc($dc)}}finally{$g.Dispose()}
  }
  if(!$ok -or !(Nonblank $b)){throw 'own editor window capture unavailable/blank'}
  $b.Save("$Out/$label.png",[Drawing.Imaging.ImageFormat]::Png)
  if($null -ne $roi){$c=$b.Clone([Drawing.Rectangle]::new($roi[0],$roi[1],$roi[2],$roi[3]),[Drawing.Imaging.PixelFormat]::Format32bppRgb);try{$mem=[IO.MemoryStream]::new();try{$c.Save($mem,[Drawing.Imaging.ImageFormat]::Png);$mem.Position=0;return (Get-FileHash -InputStream $mem).Hash}finally{$mem.Dispose()}}finally{$c.Dispose()}}
 }finally{$b.Dispose()}
}
function Click($a,[int]$x,[int]$y){
 if(![Stage3OwnNative]::Move($a.h,$x,$y,$false)){throw 'own move failed'};Start-Sleep -Milliseconds 30
 if(![Stage3OwnNative]::Button($a.h,$x,$y,$true)){throw 'own down failed'};Start-Sleep -Milliseconds 30
 if(![Stage3OwnNative]::Button($a.h,$x,$y,$false)){throw 'own up failed'};Start-Sleep -Milliseconds 250
}
function KeyTap($a,[uint32]$vk,[uint32]$scan,[bool]$ext){
 if(![Stage3OwnNative]::Key($a.h,$vk,$scan,$ext,$true) -or ![Stage3OwnNative]::Key($a.h,$vk,$scan,$ext,$false)){throw 'own key event failed'}
 Start-Sleep -Milliseconds 250
}
function Nav($a,[int]$page){Click $a ([int](175+($page+.5)*490/4)) 34;Start-Sleep -Milliseconds 300}
function Scroll($a,[int]$steps){
 [void][Stage3OwnNative]::Move($a.h,770,105,$false)
 $delta=if($steps -gt 0){-120}else{120}
 for($i=0;$i -lt [math]::Abs($steps);$i++){if(![Stage3OwnNative]::Wheel($a.h,770,105,$delta)){throw 'own wheel failed'};Start-Sleep -Milliseconds 45}
 Start-Sleep -Milliseconds 450
}
$initial=Stamp;$a=Start-Own $EditorExe $false;$editorFirstPid=$a.p.Id;$actualDpi=[Stage3OwnNative]::GetDpiForWindow($a.h)
try{
 Mark 'opened_readonly';Snap $a '01-readonly'
 Click $a 435 211;Click $a 68 471;Click $a 795 471
 Same $initial (Stamp) 'readonly card/draft/apply'
 Click $a 754 36;Snap $a '02-explicit-consent-modal';KeyTap $a 13 28 $false
 Same $initial (Stamp) 'default Cancel';Snap $a '03-cancelled'
 Click $a 754 36;Click $a 611 326
 Same $initial (Stamp) 'consent only';Mark 'offline_edit_enabled';Snap $a '04-enabled'
 Click $a 435 211;Start-Sleep -Milliseconds 500
 if((Pos 0) -ne 'orange'){throw 'actual orange card did not save live field'}
 Mark 'live_orange';Snap $a '05-orange-saved'
 $live=Stamp;Click $a 68 471;Same $live (Stamp) 'unapplied enhanced draft';Mark 'draft_no_write'
 Scroll $a 10
 Click $a 706 246
 if((Pos 1) -ne '116'){throw 'actual size card did not save live field'}
 Mark 'live_size_preserve_draft'
 $beforeDrag=Stamp
 [void][Stage3OwnNative]::Move($a.h,700,297,$false);[void][Stage3OwnNative]::Button($a.h,700,297,$true)
 Start-Sleep -Milliseconds 100
 [void][Stage3OwnNative]::Move($a.h,560,297,$true);Start-Sleep -Milliseconds 150
 [void][Stage3OwnNative]::Move($a.h,505,297,$true);Start-Sleep -Milliseconds 250
 Same $beforeDrag (Stamp) 'opacity drag before release'
 [void][Stage3OwnNative]::Button($a.h,505,297,$false);Start-Sleep -Milliseconds 500
 if((Pref 'opacity') -eq '100'){throw 'actual opacity release did not save changed value'}
 Mark 'live_opacity_release'
 # Test real native keyboard on focused slider. Distinguish ignored key from UI-only change.
 $beforeKey=Stamp;$opacityBefore=Pref 'opacity';$labelBefore=Snap $a '06-opacity-before-key' @(740,278,60,36)
 KeyTap $a 37 75 $true
 $opacityAfter=Pref 'opacity';$labelAfter=Snap $a '07-opacity-after-key' @(740,278,60,36)
 if($opacityAfter -ne $opacityBefore){$keyboardStatus='persisted'}elseif($labelBefore -ne $labelAfter){$keyboardStatus='visible-changed-unpersisted'}else{$keyboardStatus='no-observed-change'}
 [ordered]@{before=$opacityBefore;after=$opacityAfter;labelBefore=$labelBefore;labelAfter=$labelAfter;nativeArrowKeySent=$true;status=$keyboardStatus}|ConvertTo-Json|Set-Content "$Out/slider-key.json"
 if($labelBefore -ne $labelAfter -and $opacityBefore -eq $opacityAfter){throw 'keyboard changed visible opacity without durable setting'}
 Click $a 795 471
 if((Pref 'enhanced_interaction') -ne '1' -or (Pos 0) -ne 'orange' -or (Pos 1) -ne '116'){throw 'draft Apply failed or rolled live fields back'}
 Mark 'applied_draft_preserves_live';Snap $a '08-applied'
 Nav $a 1;$s=Stamp
 Click $a 383 177;Click $a 735 177
 Same $s (Stamp) 'offline theme and restore buttons';Snap $a '09-pointer-disabled-theme'
 Scroll $a 12
 Click $a 707 308
 if((Pref 'pointer') -ne '2'){throw 'actual SystemDot mode click did not save live preference'}
 Mark 'live_systemdot'
 Nav $a 3;Snap $a '10-performance-no-core-metrics'
 $s=Stamp;Scroll $a 7;Click $a 360 271
 Same $s (Stamp) 'offline cache clear disabled'
 if(!(Test-Path $marker) -or (Get-FileHash $marker).Hash -ne $markerHash){throw 'offline UI changed cache marker'}
 Snap $a '11-clear-disabled'
 Scroll $a 4
 $s=Stamp;Click $a 710 192;Click $a 520 362
 Same $s (Stamp) 'performance rate/cache draft'
 Click $a 795 471
 if((Pref 'rate') -ne '30' -or (Pref 'chasepaw_cache_on_demand') -ne '1' -or (Pref 'baked') -ne '0'){throw 'actual performance draft Apply failed'}
 Mark 'performance_draft_applied';Snap $a '12-performance-applied'
 # Return live mode before real core launch; no background bake or actual theme.
 Click $a 520 270;Click $a 795 471
 if((Pref 'baked') -ne '0' -or (Pref 'chasepaw_cache_on_demand') -ne '0'){throw 'safe live cache mode not restored'}
 Mark 'safe_cache_mode0'
 Scroll $a 10;$noStartup=Stamp;Click $a 755 275;Same $noStartup (Stamp) 'offline startup disabled';Snap $a '12b-startup-disabled'
 if((StartupSnapshot) -cne $startupBefore){throw 'offline startup control changed actual Run/shortcut'}
 if(!([IO.File]::ReadAllText($file).Contains("future_ui=真实保留"))){throw 'unknown token lost'}
}finally{Close-Own $a}
$s=Stamp;$a=Start-Own $EditorExe $false;$editorReopenPid=$a.p.Id
try{Snap $a '13-reopened-readonly';Click $a 325 211;Same $s (Stamp) 'read-only on reopen';Mark 'reopen_readonly_no_write'}finally{Close-Own $a}
Same $s (Stamp) 'reopen close'
# Actual published, uninstrumented v1.4.1 core holds the original session-wide gate.
# No --benchmark (which ignores settings), no private WM_APP messages.
$core=Start-Own $CoreExe $true
try{
 $m=[Threading.Mutex]::OpenExisting('Local\CatCursor.Windows');$m.Dispose()
 $a=Start-Own $EditorExe $false;$editorOccupiedPid=$a.p.Id
 try{
  Snap $a '14-actual-release-core-running-readonly'
  Click $a 754 36;Click $a 325 211;Click $a 68 471;Click $a 795 471
  Same $s (Stamp) 'real original core occupied gate'
  if($core.p.HasExited -or ![Stage3OwnNative]::Own($core.h,$core.p.Id)){throw 'opening/closing isolated editor affected original core'}
  Mark 'actual_release_core_blocks_edit';Snap $a '15-core-gate-still-readonly'
 }finally{Close-Own $a}
 if($core.p.HasExited){throw 'closing editor terminated original core'}
}finally{Close-Own $core}
Same $s (Stamp) 'actual old core normal exit'
# An orphan record under fixture-only LOCALAPPDATA must block the actual normal editor too.
$orphan=Join-Path $base 'cursor-theme-recovery-v2.bin'
[IO.File]::WriteAllText($orphan,'isolated synthetic orphan sentinel; not an actual journal')
$orphanHash=(Get-FileHash $orphan).Hash
$a=Start-Own $EditorExe $false
try{Snap $a '16-orphan-journal-blocks-editor';Click $a 754 36;Click $a 325 211;Click $a 68 471;Click $a 795 471;Same $s (Stamp) 'orphan journal UI refusal';if((Get-FileHash $orphan).Hash -ne $orphanHash){throw 'offline UI modified synthetic journal'};Mark 'orphan_ui_refused'}finally{Close-Own $a}
Remove-Item -LiteralPath $orphan

$cursorAfter=CursorSnapshot;$cursorAfter|Set-Content -Encoding utf8NoBOM "$Out/cursors-after.json"
$startupAfter=StartupSnapshot;$startupAfter|Set-Content -Encoding utf8NoBOM "$Out/startup-after.json"
if($startupAfter -cne $startupBefore){throw 'Unexpected actual startup Run/shortcut change'}
if($cursorAfter -cne $cursorBefore -or (Test-Path -LiteralPath $journal)){throw 'Unexpected host cursor scheme/journal change'}
if(!(Test-Path $marker) -or (Get-FileHash $marker).Hash -ne $markerHash){throw 'offline test touched cache'}
Copy-Item $file "$Out/final-fixture-preferences.txt"
[ordered]@{editor_sha=(Get-FileHash $EditorExe).Hash;core_sha=(Get-FileHash $CoreExe).Hash;editor_initial_pid=$editorFirstPid;editor_reopen_pid=$editorReopenPid;editor_with_actual_core_pid=$editorOccupiedPid;host_GetDpiForWindow=$actualDpi;renderer_scale_override=1.0;core_pid=$core.p.Id;core_closed_normally=$true;meaning='Native own-HWND mouse/keyboard/wheel on actual normal editor, direct disk-state evidence + distinct actual release core gate and independent exit. No core hot reload, no system cursor or cache operation.'}|ConvertTo-Json|Set-Content "$Out/report.json"
'PASS actual UI normal read-only, explicit consent, live offline save, draft/apply, cache/restore disabled, actual old core gate and reopen'|Set-Content "$Out/result.txt"

