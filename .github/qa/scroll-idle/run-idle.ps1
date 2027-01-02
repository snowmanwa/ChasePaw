param([string]$Exe,[string]$Dir,[string]$Mode,[string]$Evidence)
$ErrorActionPreference='Stop'
$Exe=(Resolve-Path $Exe).Path
$Dir=(New-Item -ItemType Directory -Force $Dir).FullName
$Evidence=(New-Item -ItemType Directory -Force $Evidence).FullName
$local=(New-Item -ItemType Directory -Force "$Dir/local/CatCursorPure").FullName
$baked=if($Mode -eq 'full'){'1'}else{'0'}
@('black','78','1','opacity=78','pointer=1',"baked=$baked",'rate=60','autoquiet=0','sounds=0','updates=0','updates_schema=1','language=zh-Hans','chasepaw_cursor_theme=0','chasepaw_cache_on_demand=0')|Set-Content -Encoding utf8NoBOM (Join-Path $local 'preferences.txt')
$si=[Diagnostics.ProcessStartInfo]::new()
$si.FileName=$Exe;$si.WorkingDirectory=$Dir;$si.UseShellExecute=$false
$si.Environment['LOCALAPPDATA']=(Split-Path $local)
$si.Environment['CHASEPAW_SCROLL_QA_OUT']=$Evidence
$si.Environment['CHASEPAW_SCROLL_IDLE_MODE']=$Mode
$p=[Diagnostics.Process]::Start($si)
$p.Id | Set-Content "$Evidence/pid.txt"
$sw=[Diagnostics.Stopwatch]::StartNew()
$sample=0
try {
 while(!$p.HasExited){
  if($sw.Elapsed.TotalSeconds -gt 430){throw "QA process timeout (mode $Mode pid $($p.Id))"}
  $stamp=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $ids=[System.Collections.Generic.HashSet[int]]::new()
  [void]$ids.Add($p.Id)
  $queue=[System.Collections.Generic.Queue[int]]::new()
  $queue.Enqueue($p.Id)
  $family_ok=$true
  try{
   while($queue.Count -gt 0){
    $owner=$queue.Dequeue()
    foreach($child in @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$owner")){
     if($ids.Add([int]$child.ProcessId)){$queue.Enqueue([int]$child.ProcessId)}
    }
   }
  }catch{
   $family_ok=$false
   "$stamp $($_.Exception.Message)"|Add-Content "$Evidence/family-errors.txt"
  }
  $sample++
  foreach($id in $ids){
   try{
    $proc=Get-Process -Id $id -ErrorAction Stop
    $proc.Refresh()
    if(!$proc.HasExited){
     [pscustomobject]@{sample=$sample;unix_ms=$stamp;main_pid=$p.Id;pid=$id;start_ms=([DateTimeOffset]$proc.StartTime).ToUnixTimeMilliseconds();main=($id -eq $p.Id);family_ok=$family_ok;name=$proc.ProcessName;private_bytes=$proc.PrivateMemorySize64;working_set=$proc.WorkingSet64;cpu_seconds=$proc.TotalProcessorTime.TotalSeconds}|Export-Csv -NoTypeInformation -Append "$Evidence/family.csv"
    }
   }catch{if($id -eq $p.Id -and !$p.HasExited){throw}} # ephemeral child gone between tree and sample: not a zero-memory guarantee
  }
  [void]$p.WaitForExit(1300)
 }
 if($p.ExitCode -ne 0){throw "native process exited $($p.ExitCode), inspect failure.txt"}
}finally{if(!$p.HasExited){$p.Kill($true);$p.WaitForExit()}}
