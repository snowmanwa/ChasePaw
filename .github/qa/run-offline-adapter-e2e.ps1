param([Parameter(Mandatory=$true)][string]$Probe,[Parameter(Mandatory=$true)][string]$CoreExe,[Parameter(Mandatory=$true)][string]$Out)
$ErrorActionPreference='Stop'
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows' -or (Get-CimInstance Win32_OperatingSystem).ProductType -ne 3){throw 'Run only in disposable hosted Windows CI guest'}
$Probe=(Resolve-Path $Probe).Path;$CoreExe=(Resolve-Path $CoreExe).Path
$Out=(New-Item -ItemType Directory -Force $Out).FullName
$fixture=(New-Item -ItemType Directory "$env:RUNNER_TEMP/chasepaw-offline-config-$env:GITHUB_RUN_ID-$env:GITHUB_RUN_ATTEMPT").FullName
$known=[Environment]::GetFolderPath('LocalApplicationData')
$journal=Join-Path $known 'CatCursorPure/cursor-theme-recovery-v2.bin'
# The real cursor recovery path is KnownFolder, NOT our env override. Do not touch a pre-existing record.
if(Test-Path -LiteralPath $journal){throw 'hosted guest has existing recovery journal; refuse to launch actual core'}
function Snapshot-Cursors{
 $k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Control Panel\Cursors',$false)
 if($null -eq $k){throw 'hosted current user cursor scheme unavailable'}
 try{
  @($k.GetValueNames() | Sort-Object | ForEach-Object{
   [ordered]@{name=$_;kind=$k.GetValueKind($_).ToString();value=$k.GetValue($_,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)}
  })|ConvertTo-Json -Depth 6 -Compress
 }finally{$k.Dispose()}
}
$cursorBefore=Snapshot-Cursors
$cursorBefore|Set-Content -Encoding utf8NoBOM "$Out/cursors-before.json"
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CoreObserveOwn {
 [DllImport("user32")] public static extern bool IsWindow(IntPtr wnd);
 [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr wnd,out uint pid);
 [DllImport("user32",EntryPoint="PostMessageW")] static extern bool PostMessage(IntPtr wnd,uint m,UIntPtr w,IntPtr l);
 public static bool IsOwn(IntPtr w,int pid){uint p;return IsWindow(w)&&GetWindowThreadProcessId(w,out p)!=0&&p==(uint)pid;}
 public static bool CloseOwn(IntPtr w,int pid){return IsOwn(w,pid)&&PostMessage(w,0x10,UIntPtr.Zero,IntPtr.Zero);}
}
'@
function Make-Root([string]$Tag){
 (New-Item -ItemType Directory "$fixture/$Tag").FullName
}
function Seed([string]$root,[string]$dir,[string]$text){
 $sub=(New-Item -ItemType Directory -Force "$root/$dir").FullName
 [IO.File]::WriteAllText("$sub/preferences.txt",$text,[Text.UTF8Encoding]::new($false))
}
function Stamp([string]$file){
 $item=Get-Item -LiteralPath $file
 return [pscustomobject]@{bytes=$item.Length;sha256=(Get-FileHash -LiteralPath $file).Hash;mtime_utc_ticks=$item.LastWriteTimeUtc.Ticks}
}
function Same-Stamp($a,$b,[string]$why){if($a.bytes -ne $b.bytes -or $a.sha256 -ne $b.sha256 -or $a.mtime_utc_ticks -ne $b.mtime_utc_ticks){throw "changed $why"}}
function Invoke-Probe([string]$scenario,[string]$root,[string]$tag){
 $dest=(New-Item -ItemType Directory "$Out/$tag").FullName
 $si=[Diagnostics.ProcessStartInfo]::new();$si.FileName=$Probe;$si.UseShellExecute=$false;$si.CreateNoWindow=$true
 $si.ArgumentList.Add($scenario);$si.ArgumentList.Add($dest);$si.WorkingDirectory=$fixture
 $si.Environment['LOCALAPPDATA']=$root;$si.RedirectStandardOutput=$true;$si.RedirectStandardError=$true
 $p=[Diagnostics.Process]::Start($si)
 try{
  $stdout=$p.StandardOutput.ReadToEndAsync();$stderr=$p.StandardError.ReadToEndAsync()
  if(!$p.WaitForExit(45000)){throw "adapter probe timeout $tag"}
  $stdout.GetAwaiter().GetResult()|Set-Content -Encoding utf8NoBOM "$dest/stdout.txt"
  $stderr.GetAwaiter().GetResult()|Set-Content -Encoding utf8NoBOM "$dest/stderr.txt"
  if($p.ExitCode -ne 0 -or !(Test-Path "$dest/result.txt")){throw "adapter probe $tag failed exit=$($p.ExitCode): $(Get-Content "$dest/stderr.txt" -Raw)"}
 }finally{if(!$p.HasExited){$p.Kill();[void]$p.WaitForExit(5000)}}
 return $dest
}
function Start-Core([string]$root,[string]$tag){
 $dest=(New-Item -ItemType Directory "$Out/$tag").FullName
 $si=[Diagnostics.ProcessStartInfo]::new();$si.FileName=$CoreExe;$si.UseShellExecute=$false;$si.WorkingDirectory=$fixture
 $si.Environment['LOCALAPPDATA']=$root;$si.Environment['CHASEPAW_QA_CORE_OBSERVE']=$dest
 $p=[Diagnostics.Process]::Start($si);$sw=[Diagnostics.Stopwatch]::StartNew()
 try{
  while(!$p.HasExited -and $sw.Elapsed.TotalSeconds -lt 25){
   if(Test-Path "$dest/core-state.csv"){
    $rows=@(Import-Csv "$dest/core-state.csv")
    if($rows.Count -ge 1){
     $first=$rows[0];$h=[IntPtr]([long]$first.control_hwnd)
     if([int]$first.pid -eq $p.Id -and [CoreObserveOwn]::IsOwn($h,$p.Id) -and (Test-Path "$dest/$($first.snapshot)")){
      return [pscustomobject]@{process=$p;hwnd=$h;entry=$first;dest=$dest}
     }
    }
   }
   Start-Sleep -Milliseconds 80
  }
  throw "actual normal App startup observer/HWND unavailable ($tag)"
 }catch{if(!$p.HasExited){$p.Kill();[void]$p.WaitForExit(5000)};throw}
}
function Close-Core($core){
 try{
  if(!( [CoreObserveOwn]::CloseOwn($core.hwnd,$core.process.Id) ) -or !$core.process.WaitForExit(15000)){throw 'actual own core did not exit normally'}
  if($core.process.ExitCode -ne 0){throw "actual core exit nonzero: $($core.process.ExitCode)"}
 }finally{if(!$core.process.HasExited){$core.process.Kill();[void]$core.process.WaitForExit(5000)}}
}
# Explicit schema=1 and updates=false avoid original startup migration/network; duplicate safety flags are OFF.
$canonical=[string][char]0xfeff+"black`r`n78`r`n1`r`nupdates=0`r`nupdates_schema=1`r`nsounds=0`r`nautoquiet=0`r`nbaked=0`r`nchasepaw_cache_on_demand=0`r`npointer=1`r`nchasepaw_cursor_theme=1 chasepaw_cursor_theme=1`r`nchasepaw_pause_hotkey=1 chasepaw_pause_hotkey=1`r`nfuture_token=keep_中文`r`nfuture_token=again`r`nunknown-bare`r`n"
$root=Make-Root 'actual-core'
Seed $root 'CatCursorPure' $canonical
$file="$root/CatCursorPure/preferences.txt";$before=Stamp $file
$firstCore=Start-Core $root 'core-before'
try{
 if($firstCore.entry.theme -ne 'false' -or $firstCore.entry.pointer -ne '1' -or $firstCore.entry.cache_mode -ne '0'){throw 'actual core unsafe fixture state'}
 $null=Invoke-Probe 'busy' $root 'actual-core-mutex-refusal'
 if($firstCore.process.HasExited -or ![CoreObserveOwn]::IsOwn($firstCore.hwnd,$firstCore.process.Id)){throw 'actual original core did not remain alive'}
 Same-Stamp $before (Stamp $file) 'while actual core is running'
}finally{Close-Core $firstCore}
Same-Stamp $before (Stamp $file) 'on actual core exit'
# Same session's real gate now free. Apply offline, then start an actual new normal core.
$edit=Invoke-Probe 'normal' $root 'offline-edit'
$afterEdit=Stamp $file;$secondCore=Start-Core $root 'core-after-offline-edit'
try{
 $actual=Get-Content "$($secondCore.dest)/$($secondCore.entry.snapshot)" -Raw
 $expected=Get-Content "$edit/expected-core.txt" -Raw
 if($actual -cne $expected){throw 'Actual restarted App Settings differ from old parser normalized expected offline config'}
 if($secondCore.process.Id -eq $firstCore.process.Id){throw 'expected separate actual core PID after restart'}
 if($secondCore.entry.theme -ne 'false' -or $secondCore.entry.pointer -ne '2' -or $secondCore.entry.cache_mode -ne '0'){throw 'actual restarted core unsafe fixture state'}
 Same-Stamp $afterEdit (Stamp $file) 'after actual core re-read'
}finally{Close-Core $secondCore}
Same-Stamp $afterEdit (Stamp $file) 'on restarted core exit'
[ordered]@{first_pid=$firstCore.process.Id;restart_pid=$secondCore.process.Id;first_state=$firstCore.entry;second_state=$secondCore.entry;before=$before;after_edit=$afterEdit;meaning='normal App actual core loaded old committed state, refuses edits while running, then new actual PID reads changed prefs. Restart evidence, NOT hot reload.'}|ConvertTo-Json -Depth 5|Set-Content "$Out/core-actual-readback.json"

# Each simulated existing updater/setup/recovery mutex is real named Windows gate in test session only.
# No actual updater/installer/registry manipulation, no live system cursor operations.
foreach($g in @(
 @('update-gate','Local\CatCursorRust.Update.Transaction'),
 @('setup-gate','Local\CatCursorRust.Setup.Transaction'),
 @('recovery-gate','Local\CatCursorRust.Recovery.v1')
)){
 $r=Make-Root $g[0];Seed $r 'CatCursorPure' $canonical
 $created=$false;$m=[Threading.Mutex]::new($false,$g[1],[ref]$created)
 try{if(!$created){throw "required isolated test gate already existed: $($g[1])"};$null=Invoke-Probe 'busy' $r $g[0]}finally{$m.Dispose()}
}
# An orphaned record may outlive its mutex/owner. Only create sentinel under our TEMP fixture.
$r=Make-Root 'orphan-existing';Seed $r 'CatCursorPure' $canonical
$j="$r/CatCursorPure/cursor-theme-recovery-v2.bin";[IO.File]::WriteAllText($j,'synthetic orphan sentinel - do not open/delete in adapter')
$js=Stamp $j;$fs=Stamp "$r/CatCursorPure/preferences.txt"
$null=Invoke-Probe 'busy' $r 'orphan-recovery-record'
Same-Stamp $js (Stamp $j) 'orphan recovery sentinel';Same-Stamp $fs (Stamp "$r/CatCursorPure/preferences.txt") 'orphan blocked prefs'
Remove-Item -LiteralPath $j
$null=Invoke-Probe 'no-op' $r 'orphan-removed-qa-fixture-allows'
$r=Make-Root 'orphan-race';Seed $r 'CatCursorPure' $canonical;$null=Invoke-Probe 'orphan-during-edit' $r 'orphan-after-open-blocks-commit'
$r=Make-Root 'conflict';Seed $r 'CatCursorPure' $canonical;$null=Invoke-Probe 'conflict' $r 'stale-writer-conflict'
$legacy="orange`r`n55`r`n0`r`npointer=0 fps=30 updates=0 chasepaw_cursor_theme=1 chasepaw_pawprints=1 future_legacy=preserve`r`n"
$r=Make-Root 'legacy-rust';Seed $r 'CatCursorRust' $legacy;Seed $r 'CatCursor' "rabbit`r`n78`r`n1`r`nfuture_upstream=retain`r`n";$null=Invoke-Probe 'legacy-rust' $r 'legacy-rust-priority'
$r=Make-Root 'legacy-upstream';Seed $r 'CatCursor' $legacy;$null=Invoke-Probe 'legacy-upstream' $r 'legacy-upstream'
$r=Make-Root 'sharing';Seed $r 'CatCursorPure' $canonical
$locked=[IO.File]::Open("$r/CatCursorPure/preferences.txt",[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
try{$null=Invoke-Probe 'write-blocked' $r 'actual-windows-sharing-denied'}finally{$locked.Dispose()}
$r=Make-Root 'read-only';Seed $r 'CatCursorPure' $canonical
$f="$r/CatCursorPure/preferences.txt";$attrs=[IO.File]::GetAttributes($f);[IO.File]::SetAttributes($f,($attrs -bor [IO.FileAttributes]::ReadOnly))
try{$null=Invoke-Probe 'write-blocked' $r 'actual-windows-readonly-denied'}finally{[IO.File]::SetAttributes($f,$attrs)}
$r=Make-Root 'bad-utf8';Seed $r 'CatCursorPure' $canonical;$f="$r/CatCursorPure/preferences.txt";[IO.File]::WriteAllBytes($f,[byte[]]@(0xff,0xff));$s=Stamp $f;$null=Invoke-Probe 'invalid' $r 'reject-invalid-utf8';Same-Stamp $s (Stamp $f) 'invalid UTF8'
$r=Make-Root 'too-large';Seed $r 'CatCursorPure' $canonical;$f="$r/CatCursorPure/preferences.txt";[IO.File]::WriteAllBytes($f,[byte[]]::new(65537));$s=Stamp $f;$null=Invoke-Probe 'invalid' $r 'reject-over-64KiB';Same-Stamp $s (Stamp $f) 'oversized input'
$r=Make-Root 'reparse';$outside=Make-Root 'outside';Seed $outside 'CatCursorPure' "untouched=sentinel";$s=Stamp "$outside/CatCursorPure/preferences.txt"
New-Item -ItemType Junction -Path "$r/CatCursorPure" -Target "$outside/CatCursorPure"|Out-Null
if(!((Get-Item -LiteralPath "$r/CatCursorPure").Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'junction fixture unavailable'}
$null=Invoke-Probe 'invalid' $r 'reject-junction';Same-Stamp $s (Stamp "$outside/CatCursorPure/preferences.txt") 'outside reparse sentinel'
$r=Make-Root 'reset-off';Seed $r 'CatCursorPure' "devon`n55`n0`nupdates_schema=1`nupdates=0`nchasepaw_cursor_theme=0`nfuture_reset=retain`n";$null=Invoke-Probe 'reset-safe' $r 'offline-reset-defaults'
$r=Make-Root 'reset-on';Seed $r 'CatCursorPure' "devon`n55`n0`nupdates_schema=1`nupdates=0`nchasepaw_cursor_theme=1`nfuture_reset=retain`n";$null=Invoke-Probe 'reset-blocked' $r 'offline-reset-theme-protected'
$r=Make-Root 'no-op';Seed $r 'CatCursorPure' $canonical;$null=Invoke-Probe 'no-op' $r 'no-op-byte-exact'
$cursorAfter=Snapshot-Cursors
$cursorAfter|Set-Content -Encoding utf8NoBOM "$Out/cursors-after.json"
if($cursorBefore -cne $cursorAfter -or (Test-Path -LiteralPath $journal)){throw 'offline test altered hosted cursor registry or created recovery journal'}
"PASS independent real OfflineConfig non-test API + actual normal core restart, Windows deny/guard/legacy/conflict/reset/reparse evidence; no external IPC or cursor changes."|Set-Content "$Out/result.txt"

