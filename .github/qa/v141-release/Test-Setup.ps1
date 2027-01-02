param([Parameter(Mandatory)][ValidateSet('x64','arm64')][string]$Arch,[Parameter(Mandatory)][string]$Setup,[Parameter(Mandatory)][string]$Exe,[string]$WrongArchSetup,[Parameter(Mandatory)][string]$OldSetup,[Parameter(Mandatory)][string]$OldExeSHA,[string]$OutDir,[Parameter(Mandatory)][string]$ThirdPartyLicenses,[Parameter(Mandatory)][string]$SourceCommit)
$ErrorActionPreference='Stop'
if($env:GITHUB_ACTIONS -ne 'true'){throw 'This QA fixture may run only on a disposable GitHub runner'}
$Setup=(Resolve-Path -LiteralPath $Setup).Path; $Exe=(Resolve-Path -LiteralPath $Exe).Path
$expected=if($Arch -eq 'arm64'){'Arm64'}else{'X64'}
if([Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString() -ne $expected){throw 'Wrong native test architecture'}
$sha=(Get-FileHash $Exe -Algorithm SHA256).Hash; $setupHash=(Get-FileHash $Setup -Algorithm SHA256).Hash; $licenseHash=(Get-FileHash $ThirdPartyLicenses -Algorithm SHA256).Hash; $version=([Diagnostics.FileVersionInfo]::GetVersionInfo($Exe)).ProductVersion
$profile=[Environment]::GetFolderPath('LocalApplicationData'); if([IO.Path]::GetPathRoot($profile) -ne 'C:\'){throw 'Expected C: user profile for native updater compatibility'}
$dir=Join-Path $profile ('Programs\CatCursor-Qa-'+[guid]::NewGuid().ToString('N')); $installed=Join-Path $dir 'CatCursorRust.exe'
$OldSetup=(Resolve-Path -LiteralPath $OldSetup).Path
$qa=Join-Path ([IO.Path]::GetTempPath()) ('ccr-setup-qa-'+[guid]::NewGuid().ToString('N')); New-Item -ItemType Directory $qa|Out-Null
$base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser,[Microsoft.Win32.RegistryView]::Registry64)
$unkey='Software\Microsoft\Windows\CurrentVersion\Uninstall\CatCursor.Rust_is1'; $runkey='Software\Microsoft\Windows\CurrentVersion\Run'; $runname='CatCursorPure'
$run=$base.CreateSubKey($runkey); $startup=Join-Path ([Environment]::GetFolderPath('Startup')) 'CatCursorPure.lnk'
$old=$base.OpenSubKey($unkey); if($old){$old.Dispose();throw 'Existing setup registration; disposable profile required'}
if((Test-Path -LiteralPath $startup) -or ($run.GetValueNames() -contains $runname)){throw 'Existing startup config; disposable profile required'}
$data=Join-Path $profile 'CatCursorPure';$prefs=Join-Path $data 'preferences.txt';$cache=Join-Path $data ('qa-cache-'+$PID+'.sentinel');if(Test-Path -LiteralPath $prefs){throw 'Existing preferences; refusing to overwrite'}
New-Item -ItemType Directory -Force $data|Out-Null;[IO.File]::WriteAllText($prefs,"qa=preserve-exactly"+[Environment]::NewLine);[IO.File]::WriteAllText($cache,'cache-preserve-exactly')
$prefhash=(Get-FileHash $prefs).Hash;$cachehash=(Get-FileHash $cache).Hash
$ws=New-Object -ComObject WScript.Shell; $linkHash=$null;$runVal=$null
function Invoke-Setup([string]$path,[string]$extra,[string]$name){$log=Join-Path $qa "$name.log";$proc=Start-Process -FilePath $path -ArgumentList "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /LOG=`"$log`" $extra" -Wait -PassThru;return $proc.ExitCode}
function Verify-Data{if((Get-FileHash $prefs).Hash -ne $prefhash -or (Get-FileHash $cache).Hash -ne $cachehash){throw 'Preferences/cache were modified or removed'}}
function Verify-Installed{if(!(Test-Path (Join-Path $dir 'THIRD-PARTY-LICENSES.txt')) -or !(Test-Path (Join-Path $dir 'INNO-SETUP-LICENSE.txt')) -or !(Test-Path (Join-Path $dir 'CHINESE-TRANSLATION-LICENSE.txt'))){throw 'Installer licenses missing'};if((Get-FileHash (Join-Path $dir 'THIRD-PARTY-LICENSES.txt') -Algorithm SHA256).Hash -ne $licenseHash){throw 'Installed third-party license bytes differ'};if((Get-FileHash $installed -Algorithm SHA256).Hash -ne $sha){throw 'Installed payload differs from tested standalone EXE'};$r=$base.OpenSubKey($unkey);if(-not $r){throw 'Missing HKCU uninstall registration'};try{if(([string]$r.GetValue('InstallLocation')).TrimEnd([char]92) -ne $dir.TrimEnd([char]92) -or $r.GetValue('DisplayVersion') -ne $version){throw 'Wrong registered path or version'}}finally{$r.Dispose()};$item=Get-ChildItem -LiteralPath $dir -Filter 'unins*.exe' -File;if(@($item).Count -ne 1){throw 'Expected exactly one uninstaller'};Verify-Data}
function Install([string]$name,[string]$lang='english'){$result=Invoke-Setup $Setup "/DIR=`"$dir`" /TASKS= /LANG=$lang" $name;if($result -ne 0){throw "Install failed $result"};Verify-Installed}
function Uninstall([string]$name){$u=Get-ChildItem -LiteralPath $dir -Filter 'unins*.exe' -File|Select-Object -First 1;if(-not $u){throw 'Uninstaller missing'};if((Invoke-Setup $u.FullName '' $name) -ne 0){throw 'Uninstall failed'};if(Test-Path -LiteralPath $installed){throw 'Uninstall did not remove app'};$reg=$base.OpenSubKey($unkey);if($reg){$reg.Dispose();throw 'Uninstall registration retained'};Verify-Data}
function Fixture-Startup([string]$target){$script:runVal='"'+$target+'" --startup';$run.SetValue($runname,$script:runVal,[Microsoft.Win32.RegistryValueKind]::String);$lnk=$ws.CreateShortcut($startup);$lnk.TargetPath=$target;$lnk.Arguments='--startup';$lnk.Save();$script:linkHash=(Get-FileHash $startup).Hash}
function Smoke-Installed {
 $oldLocal=$env:LOCALAPPDATA;$env:LOCALAPPDATA=Join-Path $qa 'isolated-appdata';New-Item -ItemType Directory $env:LOCALAPPDATA -Force|Out-Null
 try{$p=Start-Process -FilePath $installed -ArgumentList '--benchmark-idle' -WorkingDirectory $qa -PassThru
  if(!$p.WaitForExit(120000)){Stop-Process -Id $p.Id -Force;throw 'Installed executable smoke timed out'}
  if($p.ExitCode -ne 0 -or !(Test-Path (Join-Path $qa 'benchmark.txt'))){throw 'Installed executable failed native startup'}
 }finally{$env:LOCALAPPDATA=$oldLocal}
 Verify-Data
}
try{
  if($WrongArchSetup){$bad=(Resolve-Path -LiteralPath $WrongArchSetup).Path;if((Invoke-Setup $bad "/DIR=`"$dir`" /TASKS= /LANG=english" 'wrong-arch') -eq 0 -or (Test-Path -LiteralPath $installed)){throw 'Wrong architecture installation accepted'}}
  $created=$false;$mutex=[Threading.Mutex]::new($true,'Local\CatCursor.Windows',[ref]$created);try{if(-not $created){throw 'Application mutex exists before QA'};if((Invoke-Setup $Setup "/DIR=`"$dir`" /TASKS= /LANG=english" 'mutex-reject') -eq 0 -or (Test-Path -LiteralPath $installed)){throw 'Setup did not refuse running app'}}finally{if($created){$mutex.ReleaseMutex()};$mutex.Dispose()}
  New-Item -ItemType Directory -Force $dir|Out-Null;Copy-Item -LiteralPath $Exe -Destination $installed
  if((Invoke-Setup $Setup ('/DIR="'+$dir+'" /TASKS= /LANG=english') 'occupied-reject') -eq 0 -or (Get-FileHash $installed -Algorithm SHA256).Hash -ne $sha){throw 'Setup overwrote or accepted unmanaged portable executable'}
  Remove-Item -LiteralPath $installed;Remove-Item -LiteralPath $dir
  # Upgrade from the exact released 1.4.0 Setup; prove both old and new uninstall paths.
  function Install-Old([string]$name){
    if((Invoke-Setup $OldSetup "/DIR=`"$dir`" /TASKS= /LANG=english" $name) -ne 0){throw 'Actual old v1.4 Setup failed'}
    if((Get-FileHash $installed -Algorithm SHA256).Hash.ToLowerInvariant() -ne $OldExeSHA){throw 'Old install payload differs from published 1.4 EXE'}
    Verify-Data
  }
  Install-Old 'actual-v14-install'
  Fixture-Startup $installed
  Copy-Item -LiteralPath $Exe -Destination $installed -Force
  if((Get-FileHash $installed -Algorithm SHA256).Hash -ne $sha){throw 'Simulated exact updater payload replacement failed'}
  Uninstall 'actual-v14-uninstall-after-exe-only-update'
  if((Test-Path $startup) -or ($run.GetValueNames() -contains $runname)){throw 'Old uninstaller failed owned startup cleanup after updater payload replacement'}
  Install-Old 'actual-v14-reinstall'
  Fixture-Startup $installed
  Install 'native-v141-upgrade'
  Smoke-Installed
  if((Get-FileHash $startup).Hash -ne $linkHash -or $run.GetValue($runname) -ne $runVal){throw 'Upgrade changed user startup'}
  if((Invoke-Setup $OldSetup "/DIR=`"$dir`" /TASKS= /LANG=english" 'actual-v14-downgrade-rejected') -eq 0){throw 'Downgrade accepted'}
  Verify-Installed
  # Tampered same-version payload must not run or be removed; restore exact bytes then uninstall.
  $stream=[IO.File]::Open($installed,[IO.FileMode]::Append)
  try{$stream.WriteByte(0x71)}finally{$stream.Dispose()}
  $tamper=(Get-FileHash $installed -Algorithm SHA256).Hash
  $uninst=Get-ChildItem -LiteralPath $dir -Filter 'unins*.exe' -File|Select-Object -First 1
  if((Invoke-Setup $uninst.FullName '' 'tampered-uninstall-rejected') -eq 0 -or (Get-FileHash $installed -Algorithm SHA256).Hash -ne $tamper){throw 'Uninstall failed closed incorrectly'}
  Verify-Data
  Copy-Item -LiteralPath $Exe -Destination $installed -Force
  Verify-Installed
  Install 'owned-reinstall';if((Get-FileHash $startup).Hash -ne $linkHash -or $run.GetValue($runname) -ne $runVal){throw 'Reinstall changed user startup settings'};Uninstall 'owned-uninstall';if(Test-Path -LiteralPath $startup){throw 'Owned startup shortcut not removed'};if($run.GetValueNames() -contains $runname){throw 'Owned legacy Run value not removed'}
  Install 'foreign-install' 'chinesesimplified';Fixture-Startup (Join-Path $env:WINDIR 'System32\notepad.exe');Uninstall 'foreign-uninstall';if((Get-FileHash $startup).Hash -ne $linkHash -or $run.GetValue($runname) -ne $runVal){throw 'Foreign startup fixture incorrectly deleted or changed'}
  $summary=[ordered]@{source_commit=$SourceCommit;architecture=$Arch;version=$version;setup_sha256=$setupHash.ToLowerInvariant();installed_sha256=$sha.ToLowerInvariant();third_party_sha256=$licenseHash.ToLowerInvariant();native_startup=$true;actual_v14_setup_upgrade=$true;actual_v14_uninstaller_after_exe_only_update=$true;older_setup_downgrade_rejected=$true;tampered_payload_uninstall_rejected=$true;actual_old_setup_sha256=(Get-FileHash $OldSetup -Algorithm SHA256).Hash.ToLowerInvariant();prefs_cache_preserved=$true;owned_startup_removed=$true;foreign_startup_preserved=$true;mutex_blocked=$true;wrong_arch_rejected=[bool]$WrongArchSetup;unmanaged_portable_rejected=$true;english_install=$true;chinese_install=$true}
  if($OutDir){New-Item -ItemType Directory -Force $OutDir|Out-Null;$summary|ConvertTo-Json|Set-Content -Encoding utf8 (Join-Path $OutDir 'setup-proof.json')}
  Write-Output "SETUP_QA_PASS arch=$Arch version=$version installed_sha256=$sha prefs/cache=preserved native_startup=passed owned_startup=removed foreign_startup=preserved mutex=blocked wrong_arch_tested=$([bool]$WrongArchSetup)"
}finally{
  if(Test-Path -LiteralPath $installed){$u=Get-ChildItem -LiteralPath $dir -Filter 'unins*.exe' -File|Select-Object -First 1;if($u){Invoke-Setup $u.FullName '' 'cleanup'|Out-Null}}
  if($linkHash -and (Test-Path -LiteralPath $startup) -and (Get-FileHash $startup).Hash -eq $linkHash){Remove-Item -LiteralPath $startup}
  if($runVal -and $run.GetValue($runname) -eq $runVal){$run.DeleteValue($runname,$false)}
  if((Test-Path -LiteralPath $prefs) -and (Get-FileHash $prefs).Hash -eq $prefhash){Remove-Item -LiteralPath $prefs};if((Test-Path -LiteralPath $cache) -and (Get-FileHash $cache).Hash -eq $cachehash){Remove-Item -LiteralPath $cache};$run.Dispose();$base.Dispose()
  if($OutDir){New-Item -ItemType Directory -Force $OutDir|Out-Null;Get-ChildItem -LiteralPath $qa -Filter '*.log'|Copy-Item -Destination $OutDir;Get-ChildItem -LiteralPath $qa -Filter 'benchmark.txt'|Copy-Item -Destination $OutDir}
  Write-Output "Installer QA logs: $qa"
}
