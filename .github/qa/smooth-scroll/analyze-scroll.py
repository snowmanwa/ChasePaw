"""QA measurements: actual HWND geometry/CPU paint completion; not displayed DWM frames."""
import csv, json, math, pathlib, sys
def read(p):
    with p.open(encoding="utf-8-sig",newline="") as f:return list(csv.DictReader(f))
def ints(row,names):return [int(row[n]) for n in names.split()]
def pct(xs):
    a=sorted(xs)
    return dict(n=len(a),p50=a[math.ceil(len(a)*.5)-1] if a else None,p95=a[math.ceil(len(a)*.95)-1] if a else None,max=a[-1] if a else None)
def analyze_case(d,c):
    prefix=f"{int(c['case']):02}"
    ev=read(d/f'{prefix}-events.csv')
    posts=read(d/f'{prefix}-queued.csv')
    for e in ev:
        for k in e:e[k]=int(e[k])
    for p in posts:p.update(sequence=int(p['sequence']),enqueue_us=int(p['enqueue_us']),delta=int(p['delta']),posted=p['posted']=='true')
    wheel=sorted((e for e in ev if e['message']==0x20a and e['kind']==1),key=lambda e:e['start_us'])
    delivery=(len(wheel)==len(posts)==sum(p['posted'] for p in posts) and all(w['wheel_delta']==p['delta'] and w['start_us']>=p['enqueue_us'] for w,p in zip(wheel,posts)))
    panel=sorted((e for e in ev if e['kind']==1 and e['message']==0xf),key=lambda e:e['end_us'])
    main=[e for e in ev if e['kind']==0 and e['message']==0xf]
    child=[e for e in ev if e['kind']==2 and e['message']==0xf]
    timers=[e for e in ev if e['kind']==0 and e['message']==0x113 and e['timer_id']==4]
    start,end,maximum,px0,px1,a0,a1,dpi=ints(c,'scroll_start scroll_end scroll_max offset_start_px offset_end_px anchors_start anchors_end layout_dpi')
    scenario=c['scenario'];anim=c['anim_override']=='1'
    endpoint=start if scenario in ('steady','reverse','mixed','paced100','paced50') else min(maximum,start+48)
    expected_px=px0+round((endpoint-start)*dpi/96)
    notch=48*dpi/96
    origin=posts[0]['enqueue_us'] if posts else 0
    changed=[];prev=px0;logical=[]
    for e in panel:
        if e['end_us']<origin or e['anchors']<=0:continue
        if e['offset_px']!=prev:
            changed.append(e);prev=e['offset_px']
        logical.append(e['scroll_after'])
    offsets=[px0]+[e['offset_px'] for e in changed]
    steps=[abs(b-a) for a,b in zip(offsets,offsets[1:])]
    elapsed=lambda a,b:(a-b)/1000
    duration=lambda seq:pct([elapsed(e['end_us'],e['start_us']) for e in seq])
    dispatch=pct([elapsed(w['start_us'],p['enqueue_us']) for w,p in zip(wheel,posts)] if delivery else [])
    first_ms=elapsed(changed[0]['end_us'],origin) if changed else None
    settle_ms=elapsed(changed[-1]['end_us'],posts[-1]['enqueue_us']) if changed and posts else None
    interiors=len(set(x for x in offsets if x>px0+1 and x<expected_px-1))
    fully_painted=bool(changed) and abs(offsets[-1]-expected_px)<=2 and abs(px1-expected_px)<=2
    monotonic_single=all(b>=a-1 for a,b in zip(offsets,offsets[1:]))
    reversal=any(b<a-1 for a,b in zip(offsets,offsets[1:]))
    # For a reverse fixture, require visible outward progress BEFORE second
    # queued message and a completed visible retreat AFTER it. No state-only proof.
    reverse_visible=False;reverse_ms=None
    if scenario in ('reverse','mixed') and len(posts) in (2,3):
        anchor=[e['offset_px'] for e in changed if e['end_us']<posts[-1]['enqueue_us']]
        before=max([px0]+anchor)
        after=[e for e in changed if e['end_us']>=posts[-1]['enqueue_us'] and e['offset_px']<before-1]
        reverse_visible=before>px0+1 and reversal and bool(after)
        if after:reverse_ms=elapsed(after[0]['end_us'],posts[-1]['enqueue_us'])
    if c['backdrop_start']!=c['backdrop_active']:
        status='MATERIAL_CHANGED'
    elif c['high_contrast']=='true' and c['backdrop_active']=='true':
        status='HIGH_CONTRAST_FAIL'
    elif maximum<=0 or scenario in ('single','reverse','mixed','paced100','paced50') and maximum<48:
        status='NO_SCROLL_RANGE'
    elif not delivery or not posts:
        status='DELIVERY_UNVERIFIED'
    elif int(c['layout_errors'])!=0:
        status='LAYOUT_FAIL'
    elif scenario=='top_text':
        # Text-only top card has no child HWND to observe. Record actual
        # panel CPU paint + logical endpoint/scrollbar only, no smooth claim.
        status='TEXT_ONLY_CPU_PATH' if panel and end==endpoint and c['scrollbar_pos_end']==c['scroll_end'] and any(e['scroll_after']==endpoint for e in panel) else 'TEXT_ONLY_PATH_FAIL'
    elif not a0 or not a1 or not changed:
        status='PHYSICAL_OFFSET_UNVERIFIED'
    elif c['scrollbar_pos_end']!=c['scroll_end']:
        status='SCROLLBAR_FAIL'
    elif end!=endpoint or abs(px1-expected_px)>2:
        status='SCROLL_FAIL'
    elif not fully_painted:
        status='ENDPOINT_PAINT_UNVERIFIED'
    else:status='PASS_CPU_PATH'
    smooth='NOT_APPLICABLE'
    if scenario=='single':
        if status!='PASS_CPU_PATH':smooth='UNVERIFIED'
        elif c['high_contrast']=='true':smooth='HIGH_CONTRAST_OVERRIDE_BLOCKED'
        elif not anim:smooth='IMMEDIATE_FALLBACK' if interiors==0 and max(steps,default=0)>=notch-2 else 'DISABLED_MOTION_FAIL'
        elif interiors>=2 and monotonic_single and max(steps,default=0)<notch*.75 and first_ms is not None and first_ms<=50 and settle_ms is not None and settle_ms<=240:
            smooth='SMOOTH_HWND_PAINT_PATH'
        elif interiors==0 and max(steps,default=0)>=notch-2:smooth='IMMEDIATE_WHEEL'
        else:smooth='SMOOTH_PATH_FAIL'
    elif scenario in ('paced100','paced50'):
        if status!='PASS_CPU_PATH':smooth='UNVERIFIED'
        elif len(changed)>=len(posts)*1.5 and max(steps,default=0)<notch*.8:smooth='PACED_SMOOTH_HWND_PAINT_PATH'
        else:smooth='PACED_IMMEDIATE_OR_SKIPPED'
    elif scenario in ('reverse','mixed'):
        if status!='PASS_CPU_PATH':smooth='UNVERIFIED'
        elif reverse_visible and reverse_ms is not None and reverse_ms<=50 and settle_ms is not None and settle_ms<=240:smooth='MIXED_NET_ZERO_VISIBLE' if scenario=='mixed' else 'REVERSAL_VISIBLE'
        else:smooth='REVERSE_PATH_UNVERIFIED'
    wall,cpu0,cpu1=ints(c,'wall_us cpu_100ns_pre cpu_100ns_post')
    return dict(**c,result=status,smooth_result=smooth,dwm_present_frame_timing='UNMEASURED',display_mica_verification='UNVERIFIED_HOSTED',posts=len(posts),dispatched=len(wheel),
        main_wm_paint=len(main),panel_wm_paint=len(panel),child_wm_paint=len(child),animation_timer_ticks=len(timers),preview_timer_ticks=sum(e['message']==0x113 and e['kind']==0 and e['timer_id']==3 for e in ev),
        main_full_dirty_bounding_rect=sum(e['client_px']>0 and e['dirty_bounding_px']>=e['client_px'] for e in main),
        changed_panel_paints=len(changed),interior_offsets=interiors,first_motion_ms=first_ms,settle_after_final_enqueue_ms=settle_ms,reverse_first_direction_change_ms=reverse_ms,
        max_actual_adjacent_px_jump=max(steps,default=None),max_actual_adjacent_dip_jump=(max(steps)*96/dpi) if steps else None,actual_changed_px_step=pct(steps),
        painted_offsets=[dict(t_us=e['end_us']-origin,offset_px=e['offset_px'],scroll=e['scroll_after'],anchors=e['anchors']) for e in changed],
        animation_tick_offsets=[dict(t_us=e['end_us']-origin,offset_px=e['offset_px'],scroll=e['scroll_after'],anchors=e['anchors']) for e in timers],
        cpu_pct_single_core=(cpu1-cpu0)*10/wall if wall else None,dispatch_ms=dispatch,main_cpu_paint_ms=duration(main),panel_cpu_paint_ms=duration(panel),child_cpu_paint_ms=duration(child),
        timer_cpu_ms=duration(timers),changed_cpu_paint_interval_ms=pct([elapsed(b['end_us'],a['end_us']) for a,b in zip(changed,changed[1:])]))
def agg(d):
    cases=[analyze_case(d,c) for c in read(d/'cases.csv')]
    assert len(cases)==58 and sum(c['scenario']=='top_text' for c in cases)==2,f"incomplete {len(cases)}/58 (56 primary + 2 top text)"
    controls={p.stem:p.read_text().strip() for p in d.glob('*.txt')}
    return dict(cases=cases,controls=controls)
def gate(d,r,is_trial):
    qual=[]
    for c in r['cases']:
        if c['scenario']=='top_text':
            if c['result']!='TEXT_ONLY_CPU_PATH':qual.append(f"{c['case']}: {c['result']}")
            continue
        if c['result']!='PASS_CPU_PATH':qual.append(f"{c['case']}: {c['result']}")
        if c['scenario']=='single':
            wanted='IMMEDIATE_FALLBACK' if c['anim_override']=='0' else ('SMOOTH_HWND_PAINT_PATH' if is_trial else 'IMMEDIATE_WHEEL')
            if c['smooth_result']!=wanted:qual.append(f"{c['case']}: {c['smooth_result']} != {wanted}")
        if is_trial and c['preview_role'] in ('2','3') and (c['preview_timer_ticks']<2 or c['animation_timer_ticks']<2):
            qual.append(f"{c['case']}: preview/scroll timer coexistence UNVERIFIED")
        if is_trial and c['scenario'] in ('paced100','paced50') and c['smooth_result']!='PACED_SMOOTH_HWND_PAINT_PATH':
            qual.append(f"{c['case']}: {c['smooth_result']}")
        if c['scenario']=='mixed' and c['smooth_result']!='MIXED_NET_ZERO_VISIBLE':qual.append(f"{c['case']}: {c['smooth_result']}")
        if c['scenario']=='reverse' and c['smooth_result']!='REVERSAL_VISIBLE':
            qual.append(f"{c['case']}: {c['smooth_result']}")
    if is_trial:
        # Confirm that probes actually interrupted an in-flight notch.
        import re
        for name in ('scrollbar','tab','resize','focus-during','mouse'):
            before=r['controls'].get(name+'-before','')
            match=re.search(r'scroll=(\d+)',before)
            if not match or not 0<int(match.group(1))<48:qual.append(f"{name}: in-flight interruption UNVERIFIED ({before})")
        for name in ('scrollbar','tab','resize','focus-during-after','mouse-after'):
            if name not in r['controls']:qual.append(f"{name}: missing control result")
        before=r['controls'].get('resize-before','');after=r['controls'].get('resize','')
        pre_size=re.search(r'viewport=(\d+x\d+)',before);post_size=re.search(r'viewport=(\d+x\d+)',after)
        if not pre_size or not post_size or pre_size.group(1)==post_size.group(1):qual.append('resize: changed native viewport UNVERIFIED')
        if 'PASS_OS_ROUTED_MOUSE' not in r['controls'].get('mouse-after','') or 'same_card_selected=true' not in r['controls'].get('mouse-after',''):qual.append('mouse: actual OS-routed held press/release selection unverified or failed ('+r['controls'].get('mouse-after','')+')')
        focus=r['controls'].get('focus-during-after','')
        if 'moved=true' not in focus:qual.append(f'focus during easing: queued TAB movement UNVERIFIED ({focus})')
    print(d,'case-result counts', {s:sum(c['result']==s for c in r['cases']) for s in set(c['result'] for c in r['cases'])},'gate',qual or 'PASS')
    for c in r['cases']:
        if c['scenario'] in ('single','reverse','mixed','paced100','paced50'):
            print(c['tab'],c['scenario'],c['dpi_kind'],c['layout_dpi'],'anim',c['anim_override'],'interior',c['interior_offsets'],'first_ms',c['first_motion_ms'],'settle_ms',c['settle_after_final_enqueue_ms'],'jump_px',c['max_actual_adjacent_px_jump'],c['smooth_result'])
    return qual
if __name__=='__main__':
    both={};problems=[]
    for arg in sys.argv[1:]:
        d=pathlib.Path(arg)
        try:data=agg(d)
        except (FileNotFoundError,AssertionError) as e:
            problems.append(f'{d.name}: incomplete evidence ({e})');continue
        both[d.name]=data
        (d/'analysis.json').write_text(json.dumps(data,indent=2,ensure_ascii=False))
        failures=gate(d,data,d.name=='trial')
        # Baseline immediate path expected. Trial semantic failure is a hard QA failure.
        problems.extend(f'{d.name}: {x}' for x in failures)
    if 'base' in both and 'trial' in both:
        summary=[]
        for b,t in zip(both['base']['cases'],both['trial']['cases']):
            if t['scenario'] not in ('steady','paced100','paced50'):continue
            cpu_b=b['cpu_pct_single_core'];cpu_t=t['cpu_pct_single_core']
            summary.append(dict(tab=t['tab'],scenario=t['scenario'],dark=t['dark'],opaque=t['forced_opaque'],actual_dpi=t['actual_dpi'],
                base_cpu_pct=cpu_b,trial_cpu_pct=cpu_t,base_private_after=int(b['private_post']),trial_private_after=int(t['private_post']),
                base_panel_cpu_p95_ms=b['panel_cpu_paint_ms']['p95'],trial_panel_cpu_p95_ms=t['panel_cpu_paint_ms']['p95'],
                base_changed_paint_count=b['changed_panel_paints'],trial_changed_paint_count=t['changed_panel_paints'],
                base_max_adjacent_jump_px=b['max_actual_adjacent_px_jump'],trial_max_adjacent_jump_px=t['max_actual_adjacent_px_jump'],
                cpu_review=cpu_b is None or cpu_t is None or cpu_t>cpu_b*1.25+0.5,
                private_review=int(t['private_post'])>int(b['private_post'])+2*1024*1024))
        pathlib.Path(sys.argv[1]).parent.joinpath('smooth-paired-performance.json').write_text(json.dumps(summary,indent=2))
        print('CPU/private review flags:',sum(x['cpu_review'] for x in summary),sum(x['private_review'] for x in summary),'of',len(summary))
    if problems:raise SystemExit('Candidate smooth/scroll QA gate failed: '+', '.join(problems))
