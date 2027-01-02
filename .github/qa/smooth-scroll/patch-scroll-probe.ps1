# Apply only inside a clean scratch checkout. Do not commit instrumented source.
$ErrorActionPreference='Stop'
function Replace-Once([string]$s,[string]$old,[string]$new){
 if(([regex]::Matches($s,[regex]::Escape($old))).Count -ne 1){throw "Scroll probe anchor mismatch: $old"}
 return $s.Replace($old,$new)
}
$p=(Resolve-Path 'src/modern_settings.rs').Path
$t=[IO.File]::ReadAllText($p).Replace("`r`n","`n")
foreach($pair in @(@('wnd_proc','qa_scroll_original_main'),@('panel_proc','qa_scroll_original_panel'),@('glass_child','qa_scroll_original_child'))){
 $t=Replace-Once $t ('unsafe extern "system" fn '+$pair[0]+'(') ('unsafe extern "system" fn '+$pair[1]+'(')
}
# Scratch-only simulated SPI result, not global registry/system settings.
$motion=[regex]::Matches($t,'fn system_scroll_motion\(\)\s*->\s*bool\s*\{')
if($motion.Count -gt 1){throw 'ambiguous system motion accessor'}
if($motion.Count -eq 1){$t=$t.Insert($motion[0].Index+$motion[0].Length,'if let Some(v)=qa_scroll_motion_override(){return v;}')}
$flag=if($motion.Count -eq 1){'true'}else{'false'}
$t += "`npub(crate) const QA_SCROLL_HAS_ANIMATION:bool=$flag;`n"+[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'scroll-ui.rs.inc'))
[IO.File]::WriteAllText($p,$t)
$p=(Resolve-Path 'src/app.rs').Path
$t=[IO.File]::ReadAllText($p).Replace("`r`n","`n")
$anchor='fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{'+"`n  loop{"
$after=@'
fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{
  let mut scroll_qa=qa_scroll_app::Probe::new()?;
  loop{
   if let Err(e)=scroll_qa.tick(self){let _=std::env::var_os("CHASEPAW_SCROLL_QA_OUT").map(|p|std::fs::write(std::path::PathBuf::from(p).join("failure.txt"),&e));scroll_qa.release_mouse_on_qa_error(self);std::process::exit(2);}if self.quit{break;}
'@
$after=$after.Replace("`r`n","`n")
$t=Replace-Once $t $anchor $after
$t += "`n"+[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'scroll-app.rs.inc'))
[IO.File]::WriteAllText($p,$t)
