import json,pathlib,hashlib,subprocess,os
source,final=os.environ['SOURCE'],os.environ['FINAL']
tree=subprocess.check_output(['git','-C','final','rev-parse','HEAD^{tree}'],text=True).strip()
assert source==final=='02dc66c2b72398f6600a0e65aeb5354a63a72b3c' and tree=='db9a14678e98cdf2e42047ad84d126f0ed6ddd40'
equiv={'executable_build_commit':source,'executable_build_tree':tree,'release_commit':final,'release_tree':tree,'changed_paths':[],'build_inputs_unchanged':True,'note':'Native binaries compiled from the exact release source, no source substitution.'}
pathlib.Path('source-equivalence.json').write_text(json.dumps(equiv,indent=2)+'\n')
out=pathlib.Path('release-assets');p=out/'build-manifest.json';m=json.loads(p.read_text())
assert m['source_commit']==m['release_commit']==source and m['version']=='1.4.1'
m.update(executable_build_commit=source,source_equivalence=equiv,production_release_source_tree=tree,source_commit_semantics='Exact clean source used for native build and release.',candidate_only=False,published=False,publication_status_at_assembly='draft; GitHub release metadata is authoritative after publication',actual_v14_setup_upgrade=True,actual_v14_uninstaller_after_exe_only_update=True,old_binary_helper_auto_install_e2e_tested=False,actual_physical_desktop_tested=False,frozen_updater_actual_asset_parser_verified=True)
assert all(a['native_build']['source_commit']==source and a['setup_test']['source_commit']==source for a in m['architectures'].values())
p.write_text(json.dumps(m,indent=2)+'\n',encoding='utf-8')
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
sums=out/'SHA256SUMS.txt';sums.write_text(''.join(f'{sha(p)}  {p.name}\n' for p in sorted(out.iterdir()) if p!=sums),encoding='ascii')
assert len(list(out.iterdir()))==12
for arch,a in m['architectures'].items():
    old=f'CatCursor-Rust-v1.4.1-Windows-{arch}.exe';new=f'ChasePaw-v1.4.1-Windows-{arch}.exe'
    assert a['exe']['name']==old and sha(out/old)==a['exe']['sha256']==sha(out/new) and (out/old).stat().st_size==a['exe']['bytes']
print('EXACT_RELEASE_SOURCE',json.dumps(equiv));print('MANIFEST',sha(p),'SUMS',sha(sums))
