param([Parameter(Mandatory=$true)][string]$Exe,[Parameter(Mandatory=$true)][ValidateSet('full','demand')][string]$Scenario,[Parameter(Mandatory=$true)][string]$Out)
$ErrorActionPreference='Stop'
$Out=(New-Item -ItemType Directory -Force $Out).FullName
$fixture=(New-Item -ItemType Directory -ErrorAction Stop "$env:RUNNER_TEMP/chase-cleanup-$env:GITHUB_RUN_ID-$env:GITHUB_RUN_ATTEMPT-$Scenario").FullName
$local=(New-Item -ItemType Directory "$fixture/local").FullName
$base=(New-Item -ItemType Directory "$local/CatCursorPure").FullName
$baked=if($Scenario -eq 'full'){'1'}else{'0'}
$demand=if($Scenario -eq 'demand'){'1'}else{'0'}
@('black','78','1','opacity=78','pointer=1',"baked=$baked","chasepaw_cache_on_demand=$demand",'rate=60','autoquiet=0','sounds=0','updates=0','updates_schema=1','language=en','chasepaw_cursor_theme=0') | Set-Content -Encoding utf8NoBOM "$base/preferences.txt"
$sc='3fd8f5c28f5c28f6';$a='a'*64;$b='b'*64;$c='c'*64
# These are schema-recognized marker files, not claimed valid render payloads.
# Cleanup is explicitly a path/schema operation, independent of historical payload validity.
$marks=@(
 "frame-cache-v3/cat-0-3900.ccrp",
 "frame-cache-v6/cat-0-$sc.ccrp",
 "frame-cache-v7/cat-0-$sc.ccrp",
 "frame-cache-v8/cat-0-$sc.ccrp",
 "frame-cache-v9-$a/cat-0-$sc.ccrp",
 "frame-cache-v9-$a/cat-0-$sc.ccri",
 "frame-cache-v9-$a-arm64/cat-0-$sc.ccrp",
 "frame-cache-v10/cat-0-$sc-$a.ccrp",
 "frame-cache-v10/cat-0-$sc-$a.ccri",
 "frame-cache-v10-arm64/cat-0-$sc-$a.ccrp",
 "frame-demand-v1-$a-8664/f-00000000-$sc.ccod",
 "frame-demand-v1-$a-aa64/f-00000000-$sc.ccod",
 "frame-demand-v2-8664/coat-0-$sc-$a/f-00000000-$sc.ccod",
 "frame-demand-v2-8664/props-$sc-$a/f-00100000-$sc.ccod",
 "frame-demand-v2-aa64/coat-0-$sc-$a/f-00000000-$sc.ccod"
)
function New-Marker([string]$path,[string]$text){
 New-Item -Type Directory -Force (Split-Path $path -Parent)|Out-Null
 [IO.File]::WriteAllText($path,$text)
}
$marksBefore=@()
foreach($rel in $marks){$p=Join-Path $base $rel;New-Marker $p "schema cleanup fixture $rel";$marksBefore += [pscustomobject]@{relative=$rel;sha256=(Get-FileHash $p).Hash;bytes=(Get-Item $p).Length}}
$marksBefore|Export-Csv -NoTypeInformation "$Out/owned-before.csv"
$outside=(New-Item -ItemType Directory "$fixture/outside").FullName
$outsideSentinel=Join-Path $outside "cat-0-$sc.ccrp";New-Marker $outsideSentinel "outside root sentinel -- must survive"
$junction=Join-Path $base "frame-cache-v9-$b"
New-Item -ItemType Junction -Path $junction -Target $outside|Out-Null
if(-not ((Get-Item -LiteralPath $junction).Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'required actual reparse fixture unavailable'}
$keeps=@("$base/notes.txt","$base/frame-cache-v10/notes.txt","$base/frame-cache-v99/cat-0-$sc.ccrp",$outsideSentinel)
foreach($p in $keeps){if(!(Test-Path -LiteralPath $p)){New-Marker $p 'unrelated user sentinel'}}
$keepBefore=@($keeps|ForEach-Object {[pscustomobject]@{file=$_;sha256=(Get-FileHash -LiteralPath $_).Hash;bytes=(Get-Item -LiteralPath $_).Length}})
$keepBefore|Export-Csv -NoTypeInformation "$Out/keep-before.csv"
function Assert-MarkersIntact {
 foreach($m in $marksBefore){$p=Join-Path $base $m.relative;if(!(Test-Path -LiteralPath $p) -or (Get-FileHash -LiteralPath $p).Hash -ne $m.sha256){throw "Cancel changed recognized cache marker: $($m.relative)"}}
}
function Assert-DeletedAndPreserved {
 foreach($m in $marksBefore){if(Test-Path -LiteralPath (Join-Path $base $m.relative)){throw "Recognized file survived confirmed cleanup: $($m.relative)"}}
 foreach($m in $keepBefore){if(!(Test-Path -LiteralPath $m.file) -or (Get-FileHash -LiteralPath $m.file).Hash -ne $m.sha256 -or (Get-Item -LiteralPath $m.file).Length -ne $m.bytes){throw "Unrelated/reparse sentinel changed: $($m.file)"}}
 if(!(Test-Path -LiteralPath "$base/preferences.txt")){throw 'preferences were deleted'}
 if(-not ((Get-Item -LiteralPath $junction).Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'namespace junction was removed/replaced'}
}
# Actual Win32 modal control, scoped to the diagnostic app PID, expected title and dialog class.
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class CleanupModal {
 public delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32")] static extern bool EnumWindows(EnumProc p,IntPtr l);
 [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 [DllImport("user32")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32")] static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32")] static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32")] static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32",EntryPoint="PostMessageW")] static extern bool PostMessage(IntPtr h,uint m,UIntPtr a,IntPtr b);
 [DllImport("user32",EntryPoint="SendMessageTimeoutW",SetLastError=true)] static extern IntPtr SendMessageTimeout(IntPtr h,uint m,UIntPtr wp,IntPtr lp,uint flags,uint ms,out UIntPtr ret);
 public static IntPtr Find(int owner){
  IntPtr found=IntPtr.Zero;
  EnumWindows(delegate(IntPtr h,IntPtr l){
   uint id;GetWindowThreadProcessId(h,out id);if(id!=(uint)owner||!IsWindowVisible(h))return true;
   StringBuilder s=new StringBuilder(128),t=new StringBuilder(256);
   GetClassName(h,s,s.Capacity);GetWindowText(h,t,t.Capacity);
   if(s.ToString()=="#32770"&&t.ToString()=="Clear all local frame caches?"){found=h;return false;}return true;
  },IntPtr.Zero);
  return found;
 }
 public static int DefaultButton(IntPtr h){
  UIntPtr result;if(SendMessageTimeout(h,0x400,UIntPtr.Zero,IntPtr.Zero,2,2000,out result)==IntPtr.Zero)return -1;
  ulong v=result.ToUInt64();return ((v>>16)&65535)==0x534b?(int)(v&65535):-1;
 }
 public static bool Click(IntPtr h,int id){
  IntPtr b=GetDlgItem(h,id);
  if(b==IntPtr.Zero||GetDlgCtrlID(b)!=id||!IsWindowEnabled(b)||!IsWindowVisible(b))return false;
  return PostMessage(b,0xF5,UIntPtr.Zero,IntPtr.Zero); // actual native Button BM_CLICK
 }
}
'@
function Run-Case([string]$case,[string]$dest){
 New-Item -ItemType Directory -Force $dest|Out-Null;$dest=(Resolve-Path $dest).Path
 $native="$dest/native.csv";$events="$dest/launch-events.csv"
 'epoch_ms,kind,parent_pid,child_pid,code'|Set-Content -Encoding utf8NoBOM $events
 $si=[Diagnostics.ProcessStartInfo]::new();$si.FileName=$Exe;$si.WorkingDirectory=$fixture;$si.UseShellExecute=$false
 $si.Environment['LOCALAPPDATA']=$local;$si.Environment['CHASEPAW_QA_CLEANUP_DIR']=$dest;$si.Environment['CHASEPAW_QA_CLEANUP_SCENARIO']=$case;$si.Environment['CHASEPAW_QA_CHILD_EVENTS']=$events
 $p=[Diagnostics.Process]::Start($si);$sw=[Diagnostics.Stopwatch]::StartNew()
 $cancel=$false;$confirm=$false;$confirmChild=0
 try{
  while(!$p.HasExited -and $sw.Elapsed.TotalSeconds -lt 540){
   if(Test-Path "$dest/failure.txt"){throw (Get-Content "$dest/failure.txt" -Raw)}
   if($case -ne 'restart'){
    $dlg=[CleanupModal]::Find($p.Id)
    if($dlg -ne [IntPtr]::Zero){
     $default=[CleanupModal]::DefaultButton($dlg);if($default -ne 2){throw "actual modal did not default Cancel: $default"}
     if(!$cancel){$id=2;$phase='cancel_request'}elseif(!$confirm){$id=1;$phase='confirm_request_active_writer'}else{throw 'duplicate cleanup modal'}
     $marker=@(Import-Csv $native|Where-Object {$_.phase -eq $phase})
     if($marker.Count -ne 1){throw "dialog not tied to actual native clear button: $phase"}
     if($id -eq 1 -and $case -eq 'full'){
      $confirmChild=[int]$marker[0].child_pid
      if($confirmChild -eq 0 -or [int]$marker[0].live_bake_workers -eq 0 -or !(Get-Process -Id $confirmChild -ErrorAction SilentlyContinue)){throw 'full child no longer active at actual confirmation'}
     }
     if($id -eq 1 -and $case -eq 'demand' -and [int]$marker[0].demand_threads -ne 1){throw 'actual demand actor not active at confirmation'}
     if(![CleanupModal]::Click($dlg,$id)){throw "could not click actual modal control $id"}
     $at=[Diagnostics.Stopwatch]::StartNew()
     while([CleanupModal]::IsWindow($dlg) -and $at.Elapsed.TotalSeconds -lt 5){Start-Sleep -Milliseconds 50}
     if([CleanupModal]::IsWindow($dlg)){throw 'actual modal did not dismiss'}
     [pscustomobject]@{phase=$phase;pid=$p.Id;dialog_hwnd=$dlg.ToInt64();default_button=$default;actual_clicked_button=$id;active_child_pid=$confirmChild;active_demand_threads=$marker[0].demand_threads}|Export-Csv -Append -NoTypeInformation "$dest/modal-actions.csv"
     if($id -eq 2){Assert-MarkersIntact;'native cancel clicked, all fixture cache markers intact'|Set-Content "$dest/cancel-confirmed.txt";$cancel=$true}
     else{'native confirmation clicked'|Set-Content "$dest/confirm-confirmed.txt";$confirm=$true}
    }
   }
   Start-Sleep -Milliseconds 100
  }
  if(!$p.HasExited){throw "native cleanup timeout ($case); partial evidence"}
  if($p.ExitCode -ne 0){throw "native cleanup failed $case exit=$($p.ExitCode)"}
  $rows=@(Import-Csv $native)
  if(@($rows.pid|Select-Object -Unique).Count -ne 1 -or [int]$rows[0].pid -ne $p.Id -or @($rows|Where-Object {$_.parent_full_stage -ne '0'}).Count){throw 'wrong native PID or in-parent full raster'}
  if($case -eq 'restart'){
   if(@($rows|Where-Object {$_.phase -eq 'restart_mode0_no_cache_writer' -and $_.mode -eq '0' -and $_.child_launches -eq '0' -and $_.demand_threads -eq '0'}).Count -ne 1){throw 'restart no writer proof missing'}
  }else{
   if(!$cancel -or !$confirm){throw 'both native modal choices were not exercised'}
   foreach($phase in 'cancel_no_change','done_zero_owned_cache_bytes','after_120s_no_cache_revival','reopened_zero_owned_cache_bytes','cleanup_finished'){if(@($rows|Where-Object {$_.phase -eq $phase}).Count -ne 1){throw "missing cleanup evidence: $phase"}}
   if($case -eq 'full'){
    $terminal=@(Import-Csv $events|Where-Object {$_.kind -eq 'cancel_reaped' -and [int]$_.child_pid -eq $confirmChild})
    if($terminal.Count -ne 1){throw 'actual in-flight Devon child not confirmed cancelled and reaped'}
   }
  }
  Assert-DeletedAndPreserved
  $raw=Get-Content "$base/preferences.txt" -Raw
  if($raw -notmatch '(?m)^baked=0\r?$' -or $raw -notmatch '(?m)^chasepaw_cache_on_demand=0\r?$'){throw 'durable mode0 prefs missing'}
  "PASS $case actual UI cleanup; scope verified; mode0 saved"|Set-Content "$dest/result.txt"
 }finally{
  if(!$p.HasExited){$p.Kill();$p.WaitForExit(10000)|Out-Null}
 }
}
Run-Case $Scenario "$Out/cleanup"
Run-Case restart "$Out/restart"
Assert-DeletedAndPreserved
@($keepBefore|ForEach-Object{[pscustomobject]@{file=$_.file;sha256=(Get-FileHash -LiteralPath $_.file).Hash;bytes=(Get-Item -LiteralPath $_.file).Length}})|Export-Csv -NoTypeInformation "$Out/keep-after.csv"
$marks|ForEach-Object {[pscustomobject]@{relative=$_;exists=Test-Path -LiteralPath (Join-Path $base $_)}}|Export-Csv -NoTypeInformation "$Out/owned-after.csv"

