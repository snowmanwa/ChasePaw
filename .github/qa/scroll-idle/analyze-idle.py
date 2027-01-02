"""Process CPU time / elapsed wall time; not whole system or DWM GPU CPU."""
import csv,json,pathlib,statistics,sys
def read(p):
    with p.open(encoding='utf-8-sig',newline='') as f:return list(csv.DictReader(f))
def med(xs):return statistics.median(xs) if xs else None
def mib(x):return round(x/(1024**2),3) if x is not None else None
def analyze(d,mode,variant):
    a=read(d/'phase.csv');f=read(d/'family.csv');trace=read(d/'idle-timer-paint.csv')
    close=(d/'close-offset.txt').read_text().strip();issues=[]
    if len(set(x['pid'] for x in a))!=1:issues.append('mixed main PID')
    rows={}
    for phase,minimum,want_open in [('closed_pre',20,False),('open_pre',20,True),('scroll_active',2.1,True),('open_post',20,True),('closed_post',60,False)]:
        xs=[x for x in a if x['phase']==phase]
        if len(xs)<2 or xs[0]['edge']!='begin' or xs[-1]['edge']!='end':issues.append(phase+': incomplete');continue
        first,last=xs[0],xs[-1];elapsed=(int(last['elapsed_us'])-int(first['elapsed_us']))/1e6
        if elapsed<minimum-0.02 or any((x['settings_open']=='true')!=want_open or (x['settings_hwnd_alive']=='true')!=want_open for x in xs):issues.append(phase+': duration/HWND invalid')
        if mode=='full' and any(x['bake_state']!='2' for x in xs):issues.append(phase+': full bake not READY')
        private=[int(x['private_bytes']) for x in xs];ws=[int(x['working_set']) for x in xs]
        cpu=(int(last['cpu_100ns'])-int(first['cpu_100ns']))/1e7/elapsed*100
        # Child retirement can occur between samples; family is sampled sum,
        # not exact peak or exact cumulative CPU of short-lived processes.
        ff=[x for x in f if int(first['unix_ms'])<=int(x['unix_ms'])<=int(last['unix_ms'])]
        batches={}
        for x in ff:batches.setdefault(x['sample'],[]).append(x)
        fam=[sum(int(x['private_bytes']) for x in vs) for vs in batches.values() if any(x['main'].lower()=='true' for x in vs)]
        kids=[sum(x['main'].lower()!='true' for x in vs) for vs in batches.values()]
        valid=len(fam)>=2 and all(x['family_ok'].lower()=='true' for x in ff)
        if phase!='scroll_active' and not valid:issues.append(phase+': process family coverage unavailable')
        child_seqs={}
        for x in ff:
            if x['main'].lower()=='true':continue
            child_seqs.setdefault((x['pid'],x['start_ms']),[]).append(x)
        sampled_child_cpu=sum(max(0,float(v[-1]['cpu_seconds'])-float(v[0]['cpu_seconds'])) for v in child_seqs.values())/elapsed*100
        rows[phase]=dict(seconds=elapsed,samples=len(xs),main_cpu_pct_one_core=round(cpu,3),
          main_private_median_mib=mib(med(private)),main_private_min_mib=mib(min(private)),main_private_max_mib=mib(max(private)),main_private_end_mib=mib(private[-1]),
          main_ws_median_mib=mib(med(ws)),gdi_range=[min(int(x['gdi']) for x in xs),max(int(x['gdi']) for x in xs)],user_range=[min(int(x['user']) for x in xs),max(int(x['user']) for x in xs)],
          sampled_family_private_median_mib=mib(med(fam)) if valid else None,sampled_family_private_max_mib=mib(max(fam)) if valid else None,
          sampled_child_cpu_pct_one_core=round(sampled_child_cpu,3) if valid else None,sampled_children_max=max(kids,default=0),family_samples=len(fam),layout_dpi=first['layout_dpi'],actual_dpi=first['actual_dpi'],backdrop=first['backdrop'])
    by={x['phase']:x for x in trace}
    for phase in ('open_pre','open_post','closed_post'):
        if phase not in by or int(by[phase]['scroll_timer4'])!=0:issues.append(phase+': stale or unverified animation timer')
    if 'scroll_active' not in by or (variant=='trial' and int(by['scroll_active']['scroll_timer4'])==0):issues.append('no confirmed active scroll timer')
    if variant=='trial':
        import re
        m=re.search(r'offset=(\d+)',close)
        if not m or not 0<int(m.group(1))<48:issues.append('close was not confirmed during actual in-flight animation')
    print(mode,variant,'issues',issues or 'PASS', 'close',close)
    for phase,v in rows.items():print(phase,'CPU',v['main_cpu_pct_one_core'],'private med/end/max',v['main_private_median_mib'],v['main_private_end_mib'],v['main_private_max_mib'],'family med/max',v['sampled_family_private_median_mib'],v['sampled_family_private_max_mib'],'children',v['sampled_children_max'])
    return dict(mode=mode,variant=variant,phases=rows,trace=trace,close_offset=close,issues=issues)
if __name__=='__main__':
    root=pathlib.Path(sys.argv[1]);out={};errors=[]
    for mode in ('realtime','full'):
        for variant in ('base','trial'):
            key=mode+'-'+variant
            try:r=analyze(root/key,mode,variant);out[key]=r;errors+= [key+': '+x for x in r['issues']]
            except (FileNotFoundError,ValueError,KeyError) as e:errors.append(key+': '+str(e))
    comparisons=[]
    for mode in ('realtime','full'):
        b=out.get(mode+'-base');t=out.get(mode+'-trial')
        if not b or not t:continue
        for phase in ('closed_pre','open_pre','open_post','closed_post'):
            a=b['phases'].get(phase);c=t['phases'].get(phase)
            if not a or not c:continue
            d=dict(mode=mode,phase=phase,base=a,trial=c,cpu_delta_pp=round(c['main_cpu_pct_one_core']-a['main_cpu_pct_one_core'],3),private_delta_mib=round(c['main_private_median_mib']-a['main_private_median_mib'],3))
            d['cpu_review']=c['main_cpu_pct_one_core']>a['main_cpu_pct_one_core']*1.25+.5
            d['private_review']=d['private_delta_mib']>2
            comparisons.append(d)
    (root/'idle-analysis.json').write_text(json.dumps(dict(runs=out,comparisons=comparisons,issues=errors),indent=2))
    if errors:raise SystemExit('; '.join(errors))
