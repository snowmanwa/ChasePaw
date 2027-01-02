# Explicit independent actual Slint software composition readback, with real
# native child preview source. Renderer scale overrides are NOT monitor DPIs.
param([Parameter(Mandatory=$true)][string]$Exe,[Parameter(Mandatory=$true)][string]$Out)
$ErrorActionPreference='Stop'
$Exe=(Resolve-Path $Exe).Path
$Out=(New-Item -ItemType Directory -Force $Out).FullName
$old=$env:SLINT_SCALE_FACTOR
$failed=@()
try{
 foreach($scale in @('1.0','1.75','2.0')){
  $name=if($scale -eq '1.0'){'scale100'}elseif($scale -eq '1.75'){'scale175-renderer-override'}else{'scale200-renderer-override'}
  $dir=(New-Item -ItemType Directory -Force (Join-Path $Out $name)).FullName
  $env:SLINT_SCALE_FACTOR=$scale
  $p=Start-Process -FilePath $Exe -ArgumentList @('--qa-native-preview',"`"$dir`"") -PassThru
  $watch=[Diagnostics.Stopwatch]::StartNew()
  try{
   if(!$p.WaitForExit(45000)){throw "native preview composition timed out ($scale)"}
   if($p.ExitCode -ne 0){throw "native preview composition EXE exit $($p.ExitCode)"}
   $rows=@(Import-Csv (Join-Path $dir 'native-composition.csv'))
   if($rows.Count -ne 9 -or !(Test-Path (Join-Path $dir 'native-composition-ok.txt'))){throw "incomplete composition evidence ($scale)"}
   $target=[int][Math]::Round(222*[double]::Parse($scale,[Globalization.CultureInfo]::InvariantCulture),[MidpointRounding]::AwayFromZero)
   foreach($row in $rows){
    if([Math]::Abs([double]$row.slint_scale-[double]$scale) -gt 0.01 -or [int]$row.target_px -ne $target -or [int]$row.readback_width -ne $target -or [int]$row.readback_height -ne $target -or [int]$row.actual_dpi -le 0 -or [int]$row.worker_pid -le 0 -or [int]$row.fixed_max_delta -ne 0 -or [int]$row.fixed_nonzero_channels -ne 0){
     throw "not an exact native 1:1 composition ($scale): $($row|ConvertTo-Json -Compress)"
    }
    $globalAlpha=if([double]$row.opacity -eq 1){255}else{198}
    $idealBound=if($globalAlpha -eq 255){1}else{3}
    if([int]$row.global_alpha -ne $globalAlpha -or [int]$row.ideal_max_delta -gt $idealBound){throw "quantization exceeds documented software renderer bound ($scale)"}
    $raw=Join-Path $dir ('native-coat{0:D2}-{1}px-premul.bgra' -f [int]$row.coat,$target)
    if(!(Test-Path $raw) -or (Get-Item $raw).Length -ne $target*$target*4 -or (Get-FileHash $raw -Algorithm SHA256).Hash.ToLowerInvariant() -ne $row.source_bgra_sha256){throw "native source audit mismatch ($scale)"}
   }
   # Worker waited/reaped before bytes were admitted by production code. This
   # independent process lookup is an additional observation after QA exits.
   foreach($id in @($rows.worker_pid|Select-Object -Unique)){
    $child=Get-Process -Id ([int]$id) -ErrorAction SilentlyContinue
    if($child -and $child.ProcessName -eq [IO.Path]::GetFileNameWithoutExtension($Exe)){throw "HQ worker PID $id still running after parent QA exit"}
   }
   Get-Content (Join-Path $dir 'native-composition-ok.txt')
   [ordered]@{settings_pid=$p.Id;renderer_scale_requested=$scale;actual_dpi=@($rows.actual_dpi|Select-Object -Unique);target_px=$target;cases=$rows.Count;fixed_max_delta=($rows|ForEach-Object {[int]$_.fixed_max_delta}|Measure-Object -Maximum).Maximum;ideal_max_delta=($rows|ForEach-Object {[int]$_.ideal_max_delta}|Measure-Object -Maximum).Maximum;ideal_channels_over2=($rows|ForEach-Object {[long]$_.ideal_channels_over2}|Measure-Object -Sum).Sum;wall_ms=$watch.Elapsed.TotalMilliseconds;meaning='Actual native Slint software readbacks, scale override distinct from physical monitor DPI; child PIDs checked after GUI exit.'}|ConvertTo-Json|Set-Content (Join-Path $dir 'native-composition-manifest.json')
  }catch{
   $failed+="$scale : $_"
   "$_"|Set-Content (Join-Path $dir 'native-compose-runner-error.txt')
   Write-Warning "native composition $scale failed; preserving and continuing other targets"
  }finally{if(!$p.HasExited){Stop-Process -Id $p.Id -Force;$p.WaitForExit()}}
 }
}finally{if($null -eq $old){Remove-Item Env:SLINT_SCALE_FACTOR -ErrorAction SilentlyContinue}else{$env:SLINT_SCALE_FACTOR=$old}}
if($failed.Count){throw ($failed -join '; ')}
