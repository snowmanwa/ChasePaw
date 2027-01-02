param([string]$standalone='',[string]$label='candidate')
$ErrorActionPreference='Stop'
$exe=if($standalone){(Resolve-Path $standalone).Path}else{(Resolve-Path "proof/ChasePaw-v1.4.1-release-SEALED-Windows-$($env:ARCH).exe").Path}
$w=New-Item -Type Directory -Path "$env:RUNNER_TEMP/ordinary-release-entry-$label";$old=$env:LOCALAPPDATA;$env:LOCALAPPDATA=$w.FullName
$state=[ordered]@{entry='standalone/no args';session='hosted';has_native_pet_window=$false;graceful_quit=$false;cursor_keys_unchanged=$false;physical_input=$false}
if(-not ('CpWin' -as [type])){Add-Type -TypeDefinition @'
using System;using System.Text;using System.Runtime.InteropServices;using System.Collections.Generic;
public static class CpWin {
public delegate bool Cb(IntPtr w,IntPtr p);
[DllImport("user32.dll")] static extern bool EnumWindows(Cb v,IntPtr p);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out int p);
[DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder s,int n);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll",EntryPoint="GetWindowLongW")] public static extern int style(IntPtr h,int i);
[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
public static IntPtr[] Windows(int id){var r=new List<IntPtr>();EnumWindows((h,p)=>{int pid;GetWindowThreadProcessId(h,out pid);if(pid!=id)return true;var s=new StringBuilder(256);GetClassName(h,s,256);if(s.ToString()=="CatCursorRust.Native.v1")r.Add(h);return true;},IntPtr.Zero);return r.ToArray();}
}
'@
}
reg.exe export "HKCU\Control Panel\Cursors" "$w/before.reg" /y|Out-Null
$proc=Start-Process $exe -WorkingDirectory $w -PassThru
try{
 $sw=[Diagnostics.Stopwatch]::StartNew()
 while($sw.Elapsed.TotalSeconds -lt 12 -and !$proc.HasExited){
  Start-Sleep -Milliseconds 200
  $hs=@([CpWin]::Windows($proc.Id))
  $c=@($hs|Where-Object{([CpWin]::style($_,-20) -band 0x80000) -eq 0})
  $v=@($hs|Where-Object{[CpWin]::IsWindowVisible($_)})
  if($hs.Count -ge 4 -and $c.Count -eq 1 -and $v.Count -gt 0){$state.has_native_pet_window=$true;$state.host_hwnds=$hs.Count;$state.visible_pet_hwnds=$v.Count;[void][CpWin]::PostMessage($c[0],16,[IntPtr]::Zero,[IntPtr]::Zero);$state.graceful_quit=($proc.WaitForExit(6000) -and $proc.ExitCode -eq 0);break}
 }
 if(!$state.has_native_pet_window){$state.session_observation='NO_VISIBLE_NATIVE_OVERLAY';$hs=@([CpWin]::Windows($proc.Id));$state.host_hwnds=$hs.Count;if(!$proc.HasExited){foreach($h in $hs){[void][CpWin]::PostMessage($h,16,[IntPtr]::Zero,[IntPtr]::Zero)};$null=$proc.WaitForExit(1000)}}
}finally{if(!$proc.HasExited){$proc.Kill();$proc.WaitForExit()};reg.exe export "HKCU\Control Panel\Cursors" "$w/after.reg" /y|Out-Null
 if((Test-Path "$w/before.reg") -and (Test-Path "$w/after.reg")){$state.cursor_keys_unchanged=(Get-FileHash "$w/before.reg").Hash -ceq (Get-FileHash "$w/after.reg").Hash}else{$state.cursor_keys_unchanged=$null}
 $env:LOCALAPPDATA=$old;$report=if($label -eq 'candidate'){'proof/normal-exe.json'}else{"proof/normal-$label.json"};$state|ConvertTo-Json|Tee-Object $report
}
if($state.has_native_pet_window -and !$state.graceful_quit){throw 'normal standalone visible but did not exit cleanly'}
if($state.cursor_keys_unchanged -eq $false){throw 'normal default launch touched cursor settings'}
