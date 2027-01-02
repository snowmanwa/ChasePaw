
#[cfg(test)]
#[test]
fn frozen_v141_actual_release() {
 let dir=std::path::PathBuf::from(std::env::var_os("CHASEPAW_V141_FIXTURE").unwrap());
 let manifest=std::fs::read(dir.join("build-manifest.json")).unwrap(); let sums=std::fs::read(dir.join("SHA256SUMS.txt")).unwrap();
 let metadata=std::fs::read(dir.join("api.json")).unwrap();let json:serde_json::Value=serde_json::from_slice(&metadata).unwrap();
 let mut record=Vec::new();
 for arch in [TargetArch::X64,TargetArch::Arm64] {
  let name=asset_name_for("v1.4.1",arch);
  let asset=parse_release_metadata_for_repo(&metadata,"v1.4.1",env!("CHASEPAW_PREVIOUS_VERSION"),arch,RepoSlug::New).expect("frozen old metadata route");
  let fallback=parse_manifest_for(&manifest,&sums,"v1.4.1",env!("CHASEPAW_PREVIOUS_VERSION"),arch).expect("frozen old fallback manifest");
  assert_eq!((asset.size,asset.sha256),(fallback.size,fallback.sha256));
  let bytes=std::fs::read(dir.join(&name)).unwrap();
  assert_eq!(asset.size,bytes.len() as u64);assert_eq!(asset.sha256, <[u8;32]>::from(Sha256::digest(&bytes)));
  assert_eq!(bytes,std::fs::read(dir.join(format!("ChasePaw-v1.4.1-Windows-{}.exe",arch.label()))).unwrap());
  assert!(verify_pe_for(&mut std::io::Cursor::new(&bytes),asset.size,arch.machine()));
  let wrong=if arch==TargetArch::X64{TargetArch::Arm64}else{TargetArch::X64};assert!(!verify_pe_for(&mut std::io::Cursor::new(&bytes),asset.size,wrong.machine()));
  if arch==TARGET_ARCH {verify_downloaded_file(&asset,&dir.join(&name)).expect("actual frozen file integrity verifier");}
  assert!(parse_release_metadata_for_repo(&metadata,"v1.4.1","1.4.1",arch,RepoSlug::New).is_err());
  for flag in ["draft","prerelease"] { let mut j=json.clone(); j[flag]=serde_json::Value::Bool(true);assert!(parse_release_metadata_for_repo(&serde_json::to_vec(&j).unwrap(),"v1.4.1",env!("CHASEPAW_PREVIOUS_VERSION"),arch,RepoSlug::New).is_err()); }
  let mut j=json.clone();let v=j["assets"].as_array_mut().unwrap();v.retain(|a|a["name"].as_str()!=Some(name.as_str()));assert!(parse_release_metadata_for_repo(&serde_json::to_vec(&j).unwrap(),"v1.4.1",env!("CHASEPAW_PREVIOUS_VERSION"),arch,RepoSlug::New).is_err());
  let mut j=json.clone();let v=j["assets"].as_array_mut().unwrap();let orig=v.iter().find(|a|a["name"].as_str()==Some(name.as_str())).unwrap().clone();v.push(orig);assert!(parse_release_metadata_for_repo(&serde_json::to_vec(&j).unwrap(),"v1.4.1",env!("CHASEPAW_PREVIOUS_VERSION"),arch,RepoSlug::New).is_err());
  let mut broken=sums.clone();let start=broken.windows(name.len()).position(|x|x==name.as_bytes()).unwrap();let h=start-66;broken[h]=if broken[h]==b'0'{b'1'}else{b'0'};assert!(parse_manifest_for(&manifest,&broken,"v1.4.1",env!("CHASEPAW_PREVIOUS_VERSION"),arch).is_err());
  record.push(format!("{} {} {} bytes; direct API/fallback verified",arch.label(),name,asset.size));
 }
 println!("FROZEN_V141_X64_ARM64_ACCEPTED {}",record.join(" | "));
}
