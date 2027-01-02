# QA-only normal App state observation; never patch committed/delivered production sources.
# Apply only in an isolated hosted Windows diagnostic checkout after exact product build.
$ErrorActionPreference='Stop'
$src=(Resolve-Path 'src/app.rs').Path
$s=[IO.File]::ReadAllText($src).Replace("`r`n","`n")
$a='fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{
  loop{'
$b='fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{
  // QA ONLY: observe actual core state; no alternate business logic or IPC shim.
  let mut qa_config_read=qa_core_config_probe::Probe::new()?;
  loop{
   if let Some(p)=qa_config_read.as_mut(){p.record_if_changed(self)?;}'
$a=$a.Replace("`r`n","`n");$b=$b.Replace("`r`n","`n")
if(([regex]::Matches($s,[regex]::Escape($a))).Count -ne 1){throw 'The exact App normal run anchor changed; do not silently patch different code'}
$s=$s.Replace($a,$b)
$s+="`n"+[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'core-config-observe.rs.inc'))
[IO.File]::WriteAllText($src,$s)

