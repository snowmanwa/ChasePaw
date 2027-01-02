import json,hashlib,pathlib,sys,struct,re,shutil
arch,source,art,out=sys.argv[1:]
p=pathlib.Path(art);d=pathlib.Path(out)
native=json.loads((p/'build-proof.json').read_text(encoding='utf-8-sig'))
assert native['source']==source and native['tree']=='db9a14678e98cdf2e42047ad84d126f0ed6ddd40' and native['arch']==arch and native['version']=='1.4.1' and native['native_tests_passed'] and native['signature']=='NotSigned'
raw=(p/f'ChasePaw-v1.4.1-release-SEALED-Windows-{arch}.exe').read_bytes()
sha=hashlib.sha256(raw).hexdigest()
assert len(raw)==native['bytes'] and native['sha256']==sha
o=struct.unpack_from('<I',raw,60)[0];machine=struct.unpack_from('<H',raw,o+4)[0];assert machine=={'x64':0x8664,'arm64':0xaa64}[arch]
def u32(at):return struct.unpack_from('<I',raw,at)[0]
def u16(at):return struct.unpack_from('<H',raw,at)[0]
assert u16(o+24)==0x20b and u16(o+24+68)==2
assert u32(o+24+112+8*4)==0 and u32(o+24+116+8*4)==0,'Unexpected signature directory'
sec=o+24+u16(o+20); sections=[(u32(i+12),max(u32(i+8),u32(i+16)),u32(i+20)) for i in range(sec,sec+40*u16(o+6),40)]
def loc(rva):
 for v,n,r in sections:
  if v<=rva<v+n:return r+rva-v
 raise ValueError(f'bad RVA {rva}')
offset=loc(u32(o+24+120));dll=[]
for at in range(offset,offset+200*20,20):
 name=u32(at+12)
 if not name:break
 j=loc(name);dll.append(raw[j:raw.index(b'\0',j)].decode('ascii'))
assert dll and not any(re.search(r'(vcruntime|msvcp|msvcr)\d+',x,re.I) for x in dll),dll
results=json.loads((p/'native-assertions.json').read_text(encoding='utf-8-sig'))
assert all((x.get('exit')==0 or x.get('result')=='PASS') and all('0 failed' in s for s in x['summary']) for x in results)
count=sum(int(re.search(r'(\d+) passed',s).group(1)) for x in results for s in x['summary']);assert count>=67 and count==native['native_tests_passed']
d.mkdir(parents=True,exist_ok=True)
native.update(source_commit=source,architecture=arch,pe_machine=f'0x{machine:04x}',native_tests_passed=count,dynamic_msvc_runtime=False,exe={'name':'CatCursorRust.exe','bytes':len(raw),'sha256':sha},imports=dll,ordinary_entry=json.loads((p/'normal-exe.json').read_text(encoding='utf-8-sig')))
(d/'build-proof.json').write_text(json.dumps(native,indent=2))
print('SEALED_EXE',arch,sha,len(raw),count,dll)
