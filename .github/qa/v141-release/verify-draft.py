import pathlib,hashlib,json
r=json.load(open('draft.json'));out=pathlib.Path('release-assets')
assert r['draft'] is True and r['prerelease'] is False and r['tag_name']=='v1.4.1'
assets={a['name']:a for a in r['assets']}
assert len(assets)==len(r['assets'])==12 and set(assets)=={p.name for p in out.iterdir()}
for p in sorted(out.iterdir()):
 a=assets[p.name];h=hashlib.sha256(p.read_bytes()).hexdigest()
 assert a['state']=='uploaded' and a['size']==p.stat().st_size and a['digest']=='sha256:'+h, (p.name,a.get('digest'),h,a.get('state'))
 print('DRAFT_ASSET',p.name,a['size'],a['digest'])
print('VERIFIED_DRAFT',r['id'],r['html_url'],r['draft'])
