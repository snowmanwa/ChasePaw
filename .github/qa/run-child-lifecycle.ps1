param([Parameter(Mandatory=$true)][string]$Exe,[Parameter(Mandatory=$true)][string]$Out,
 [Parameter(Mandatory=$true)][ValidateSet('normal','rapid','crash','denied','parentkill','seed')][string]$Scenario,
 [string]$SeedLocalAppData='')
$ErrorActionPreference='Stop'
$Out=(New-Item -Type Directory -Force $Out).FullName
$dir=(New-Item -Type Directory -ErrorAction Stop "$env:RUNNER_TEMP/chase-child-$env:GITHUB_RUN_ID-$env:GITHUB_RUN_ATTEMPT-$Scenario").FullName
$appdata=(New-Item -Type Directory "$dir/local").FullName
$cfg=New-Item -Type Directory "$appdata/CatCursorPure"
@('black','78','1','opacity=78','pointer=1','baked=1','rate=60','autoquiet=0','sounds=0','updates=0','updates_schema=1','language=zh-Hans','chasepaw_cursor_theme=0') | Set-Content -Encoding utf8NoBOM (Join-Path $cfg 'preferences.txt')
if($SeedLocalAppData){
 # Same exact production black file, copied from prior authentic isolated normal run.
 $base=Join-Path $SeedLocalAppData 'CatCursorPure'
 $packs=@(Get-ChildItem $base -File -Recurse -Filter 'cat-0-*.ccrp')
 if($packs.Count -ne 1){throw 'expected one authentic black seed'}
 $seed=$packs[0]
 $side=[IO.Path]::ChangeExtension($seed.FullName,'ccri')
 if(!(Test-Path -LiteralPath $side)){throw 'authentic black sidecar missing'}
 foreach($f in @($seed,(Get-Item -LiteralPath $side))){
  $rel=[IO.Path]::GetRelativePath($base,$f.FullName)
  $target=Join-Path (Join-Path $appdata 'CatCursorPure') $rel
  New-Item -Type Directory -Force (Split-Path $target -Parent) | Out-Null
  Copy-Item -LiteralPath $f.FullName -Destination $target
  [IO.File]::SetLastWriteTimeUtc($target,$f.LastWriteTimeUtc)
  if((Get-FileHash -Algorithm SHA256 -LiteralPath $target).Hash -ne (Get-FileHash -Algorithm SHA256 -LiteralPath $f.FullName).Hash){throw 'seed copy hash mismatch'}
 }
}
$appdata|Set-Content "$Out/fixture-localappdata.txt"
$eventfile="$Out/launch-events.csv"; $native="$Out/native.csv"
'epoch_ms,kind,parent_pid,child_pid,code'|Set-Content -Encoding utf8NoBOM $eventfile
$si=[Diagnostics.ProcessStartInfo]::new()
$si.FileName=$Exe;$si.WorkingDirectory=$dir;$si.UseShellExecute=$false
$si.Environment['LOCALAPPDATA']=$appdata
$si.Environment['CHASEPAW_QA_CHILD_CSV']=$native
$si.Environment['CHASEPAW_QA_CHILD_SCENARIO']=$Scenario
$si.Environment['CHASEPAW_QA_CHILD_EVENTS']=$eventfile
if($Scenario -eq 'denied'){$si.Environment['CHASEPAW_QA_BAKE_FAULT']='access_denied'}
$p=[Diagnostics.Process]::Start($si); $watch=[Diagnostics.Stopwatch]::StartNew()
$known=@{};$observed=@{};$childPeaks=@{};$launchPids=[Collections.Generic.HashSet[int]]::new()
$sample=0;$lastT=0L;$intervals=[Collections.Generic.List[double]]::new();$parentPeak=0L;$sumPeak=0L;$maxLive=0
$fired=$false;$killedPid=0;$killRecovered=$false
try{
 while(!$p.HasExited -and $watch.Elapsed.TotalSeconds -lt 1830){
  $tick=$watch.ElapsedMilliseconds
  if(Test-Path "$Out/failure.txt"){throw (Get-Content "$Out/failure.txt" -Raw)}
  foreach($line in (Get-Content $eventfile)){
   if($line -match '^\d+,launch,(\d+),(\d+),0$'){
    if([int]$Matches[1] -ne $p.Id){throw 'wrong parent in CreateProcess launch evidence'}
    $id=[int]$Matches[2]
    if($launchPids.Add($id)){
     $child=Get-Process -Id $id -ErrorAction SilentlyContinue
     if($child){try{$null=$child.Handle;if(!$child.HasExited -and [StringComparer]::OrdinalIgnoreCase.Equals([IO.Path]::GetFullPath($child.Path),[IO.Path]::GetFullPath($Exe)) -and $child.StartTime -ge $p.StartTime){$known[$id]=$child}}catch{}}
    }
   }
  }
  $p.Refresh()
  if($p.HasExited){break}
  $parentBytes=$p.PrivateMemorySize64;$parentWs=$p.WorkingSet64
  $epoch=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $sum=0L;$live=@();$sample++
  foreach($id in @($known.Keys)){
   $child=$known[$id];$child.Refresh()
   if(!$child.HasExited){
    try{
     $priv=$child.PrivateMemorySize64;$ws=$child.WorkingSet64
     if($child.HasExited){continue}
     $sum+=$priv;$live+=,$child;$observed[$id]=1
     if(!$childPeaks.ContainsKey($id) -or $priv -gt $childPeaks[$id]){$childPeaks[$id]=$priv}
     [pscustomobject]@{sample=$sample;epoch_ms=$epoch;parent_pid=$p.Id;child_pid=$id;private_bytes=$priv;working_set_bytes=$ws}|Export-Csv -NoTypeInformation -Append "$Out/child-samples.csv"
    }catch{if(!$child.HasExited){throw}}
   }
  }
  $total=$parentBytes+$sum;$parentPeak=[Math]::Max($parentPeak,$parentBytes);$sumPeak=[Math]::Max($sumPeak,$total);$maxLive=[Math]::Max($maxLive,$live.Count)
  if($lastT){$intervals.Add(($tick-$lastT)/1.0)};$lastT=$tick
  [pscustomobject]@{sample=$sample;epoch_ms=$epoch;t_ms=$tick;parent_pid=$p.Id;parent_private_bytes=$parentBytes;parent_working_set_bytes=$parentWs;live_cold_child_count=$live.Count;live_cold_child_pids=($live.Id -join ';');cold_child_private_sum=$sum;simultaneous_parent_plus_cold_children_private=$total}|Export-Csv -NoTypeInformation -Append "$Out/simultaneous.csv"
  if($live.Count -gt 1){throw 'overlapping cold children observed'}
  if(!$fired -and $Scenario -in 'crash','parentkill' -and (Test-Path $native)){
   if((Get-Content $native -Tail 20) -match ',active_child_for_external_kill,'){
    if($live.Count -ne 1){throw 'active worker marker but no live exact cold child; external kill not verified'}
    $victim=$live[0];$killedPid=$victim.Id;$fired=$true
    if($Scenario -eq 'parentkill'){
     # Intentionally not Kill(true): kill parent ONLY, kernel Job must reap child.
     $p.Kill()
     if(!$p.WaitForExit(10000)){throw 'parent kill did not complete'}
     $killRecovered=$victim.WaitForExit(10000)
     "parent_pid=$($p.Id);child_pid=$killedPid;child_exited_due_to_parent_only_kill=$killRecovered"|Set-Content "$Out/kernel-job-reap.txt"
     if(!$killRecovered){throw 'Job failed to reclaim exact child after parent-only force kill'}
     break
    }else{
     $victim.Kill()
     if(!$victim.WaitForExit(10000)){throw 'external child-only crash did not complete'}
     "crashed_child_pid=$killedPid;parent_alive_after_child_kill=$(!$p.HasExited)"|Set-Content "$Out/external-child-kill.txt"
     if($p.HasExited){throw 'parent died when only child killed'}
    }
   }
  }
  $remaining=300-($watch.ElapsedMilliseconds-$tick)
  if($remaining -gt 0){Start-Sleep -Milliseconds $remaining}
 }
 if(!$p.HasExited){throw "Scenario timeout $Scenario; partial evidence only"}
 if($Scenario -eq 'parentkill'){
  if(!$fired -or !$killRecovered){throw 'parent-only kill/reap not observed'}
 }elseif($p.ExitCode -ne 0){throw "Native QA scenario $Scenario failed: $($p.ExitCode)"}

 $events=@(Import-Csv $eventfile)
 $launched=@($events|Where-Object {$_.kind -eq 'launch'})
 $done=@($events|Where-Object {$_.kind -in 'exit','cancel_reaped'})
 $active=[Collections.Generic.HashSet[int]]::new()
 foreach($r in $events){
  if($r.kind -eq 'launch'){if($active.Count -ne 0 -or !$active.Add([int]$r.child_pid)){throw 'parent logged overlapping child generations'}}
  elseif($r.kind -in 'exit','cancel_reaped'){if(!$active.Remove([int]$r.child_pid)){throw 'terminal event without launch'}}
  elseif($r.kind -eq 'reap_failed'){throw 'parent could not confirm child reaping'}
 }
 $expected=switch($Scenario){ 'normal'{2};'rapid'{2};'crash'{1};'denied'{0};'parentkill'{1};'seed'{1} }
 if($launched.Count -ne $expected){throw "expected $expected actual successful launches; got $($launched.Count)"}
 if($observed.Count -ne $expected){throw 'not all launched child PIDs observed live in external sampler'}
 if($Scenario -ne 'parentkill' -and $active.Count -ne 0){throw 'missing verified terminal child event'}
 if($Scenario -eq 'normal' -and @($done|Where-Object {$_.kind -eq 'exit' -and $_.code -eq '0'}).Count -ne 2){throw 'normal children did not both exit success'}
 if($Scenario -eq 'seed' -and @($done|Where-Object {$_.kind -eq 'exit' -and $_.code -eq '0'}).Count -ne 1){throw 'authentic seed child did not exit success'}
 if($Scenario -eq 'rapid' -and @($done|Where-Object {$_.kind -eq 'cancel_reaped'}).Count -ne 2){throw 'rapid scenario did not reap both cancelled children'}
 if($Scenario -eq 'denied' -and @($events|Where-Object {$_.kind -eq 'injected_access_denied'}).Count -ne 1){throw 'injection missing'}
 if($Scenario -in 'crash','parentkill' -and !$fired){throw 'external force-kill was not executed'}
 $rows=@(Import-Csv $native)
 if($Scenario -eq 'parentkill'){$rows=@($rows|Where-Object {$_.parent_full_stage_calls -ne ''})} # forced process death may tear only the final CSV line
 if(@($rows.pid|Select-Object -Unique).Count -ne 1 -or $rows[0].pid -ne "$($p.Id)" -or @($rows|Where-Object {$_.parent_full_stage_calls -ne '0'}).Count){throw 'wrong PID or parent native full-bake fallback observed'}
 if($Scenario -eq 'normal'){
  $samples=@(Import-Csv "$Out/simultaneous.csv")
  $checkpoints=@()
  foreach($name in @('initial_black_ready_child_exited','black_after_120s_child_exit','devon_ready_child_exited','devon_closed_child_exited','devon_after_120s_child_exit_closed','black_return_warm_zero_launch')){
   $marker=$rows|Where-Object {$_.phase -eq $name}|Select-Object -First 1
   if(!$marker){throw "missing $name"}
   $mark=[int64]$marker.epoch_ms
   $near=$samples|Sort-Object {[math]::Abs([int64]$_.epoch_ms-$mark)}|Select-Object -First 1
   if([math]::Abs([int64]$near.epoch_ms-$mark) -gt 1500){throw "no external simultaneous measurement near $name"}
   if($name -like '*120s*' -and [int]$near.live_cold_child_count -ne 0){throw "child still alive at $name"}
   $checkpoints += [pscustomobject]@{phase=$name;offset_ms=([int64]$near.epoch_ms-$mark);parent_private_bytes=$near.parent_private_bytes;live_cold_child_count=$near.live_cold_child_count;cold_child_private_sum=$near.cold_child_private_sum;parent_plus_bake_children_private=$near.simultaneous_parent_plus_cold_children_private}
  }
  $checkpoints|Export-Csv -NoTypeInformation "$Out/checkpoints.csv"
  foreach($phase in 'black_after_120s_child_exit','devon_after_120s_child_exit_closed','black_return_warm_zero_launch','normal_finished'){
   $r=@($rows|Where-Object {$_.phase -eq $phase})
   if($r.Count -ne 1 -or $r[0].active_child_pid -ne '0'){throw "missing/incomplete $phase"}
  }
 }
 if($Scenario -eq 'seed' -and @($rows|Where-Object {$_.phase -eq 'seed_black_complete'}).Count -ne 1){throw 'authentic seed did not finish'}
 if($Scenario -eq 'rapid' -and @($rows|Where-Object {$_.phase -eq 'rapid_after_30s_no_stale_publication'}).Count -ne 1){throw 'rapid stability tail not observed'}
 if($Scenario -in 'crash','denied' -and @($rows|Where-Object {$_.phase -eq 'failure_after_30s_no_retry'}).Count -ne 1){throw 'failure stable fallback tail not observed'}
}finally{
 if(!$p.HasExited){$p.Kill();$p.WaitForExit(10000)|Out-Null}
 # Cleanup only processes created by this isolated diagnostic parent, after evidence.
 foreach($child in $known.Values){$child.Refresh();if(!$child.HasExited){if(!$child.WaitForExit(10000)){$child.Kill();$child.WaitForExit(10000)|Out-Null}}}
 $sorted=@($intervals|Sort-Object)
 $median=if($sorted.Count){$sorted[[int][math]::Floor(($sorted.Count-1)/2)]}else{$null}
 $per=@($childPeaks.GetEnumerator()|ForEach-Object{[pscustomobject]@{pid=$_.Key;sampled_peak_private_bytes=$_.Value}})
 [pscustomobject]@{scenario=$Scenario;parent_pid=$p.Id;launch_events_seen=$launchPids.Count;children_observed=$observed.Count;sample_count=$sample;median_interval_ms=$median;sampled_peak_parent_bytes=$parentPeak;sampled_peak_simultaneous_parent_plus_bake_children_bytes=$sumPeak;max_live_bake_children=$maxLive;per_child_sampled_peak_private=$per;parentkill_child_recovered=$killRecovered} | ConvertTo-Json -Depth 4 | Set-Content "$Out/memory-summary.json"
 Get-ChildItem "$appdata/CatCursorPure" -File -Recurse | Where-Object {$_.Extension -in '.ccrp','.ccri','.tmp'} | Select-Object Name,Length,LastWriteTimeUtc | Export-Csv -NoTypeInformation "$Out/final-cache-files.csv"
}

