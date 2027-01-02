"""Only actual Windows native raster outputs; physical-size targets, not monitor DPI proof."""
import csv,json,pathlib,statistics,struct,sys,zlib
root=pathlib.Path(sys.argv[1])
with (root/'metrics.csv').open(newline='') as f: rows=list(csv.DictReader(f))
assert len(rows)==90 and len({(r['coat'],r['layout_dpi'],r['logical_size']) for r in rows})==90
summary=[]
for dpi in ('96','168','192'):
 for size in ('193','222'):
  a=[r for r in rows if r['layout_dpi']==dpi and r['logical_size']==size];assert len(a)==15
  def mean(k):return statistics.mean(float(r[k]) for r in a)
  def median(k):return statistics.median(float(r[k]) for r in a)
  d={'layout_dpi_target':int(dpi),'logical_side':int(size),'physical_side':int(a[0]['physical_side']),'coats':len(a)}
  for metric in ('alpha_mae','dark_mae','light_mae','dark78_mae'):
   old=mean('old_'+metric);new=mean('new_'+metric)
   d[metric]={'old_mean':round(old,3),'hq_mean':round(new,3),'reduction_pct':round(100*(1-new/max(old,1e-9)),1),
     'improved_coats':sum(float(r['new_'+metric])<float(r['old_'+metric]) for r in a)}
  d['old_iou_mean']=round(mean('old_iou'),5);d['hq_iou_mean']=round(mean('new_iou'),5)
  d['mid_native_per_fit_min']=round(min(float(r['mid_native_per_fit']) for r in a),3)
  d['ref_native_per_fit_min']=round(min(float(r['ref_native_per_fit']) for r in a),3)
  d['mid_native_render_median_ms']=median('mid_render_ms');d['mid_fit_median_ms']=median('mid_fit_ms')
  d['ref_native_render_median_ms']=median('ref_render_ms');d['ref_fit_median_ms']=median('ref_fit_ms')
  summary.append(d);print(json.dumps(d))
(root/'quality-summary.json').write_text(json.dumps({'scope':'Native D2D 96dpi offscreen, true 193/338/386/222/389/444 target pixels, not physical screen or Slint presentation. MID scale3 vs independent scale4.5 native reference. Legacy actual GDI160 stretch; HQ actual GDI 1:1 composition. Reference is high-sample same renderer, not ground truth.','targets':summary},indent=2))
def write_png(path,w,h,rgb):
    def chunk(t,b):return struct.pack('>I',len(b))+t+b+struct.pack('>I',zlib.crc32(t+b)&0xffffffff)
    body=b''.join(b'\x00'+rgb[y*w*3:(y+1)*w*3] for y in range(h))
    path.write_bytes(b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))+chunk(b'IDAT',zlib.compress(body,7))+chunk(b'IEND',b''))
def opaque_rgb(data,n):
    assert len(data)==n*n*4
    out=bytearray(n*n*3);out[0::3]=data[2::4];out[1::3]=data[1::4];out[2::3]=data[0::4]
    return out
# 1:1 contact sheets: rows black/golden/Devon, columns legacy160, HQ3x,
# independent reference4.5x; no screenshot interpolation whatsoever.
for dpi,n in [(96,222),(168,389),(192,444)]:
 for matte in ('dark','light','dark78'):
  margin=12;w=3*n+4*margin;h=3*n+4*margin
  sheet=bytearray([96,100,108])*(w*h)
  for row,coat in enumerate((0,3,13)):
   for col,kind in enumerate(('old','hq','ref')):
    prefix=f'coat{coat:02}-dpi{dpi}-n{n}-{kind}-{matte}'
    data=(root/(prefix+'.bgra')).read_bytes();rgb=opaque_rgb(data,n)
    write_png(root/(prefix+'.png'),n,n,rgb)
    x=margin+col*(n+margin);y=margin+row*(n+margin)
    for sy in range(n):
      dst=((y+sy)*w+x)*3;sheet[dst:dst+n*3]=rgb[sy*n*3:(sy+1)*n*3]
  write_png(root/f'comparison-dpi{dpi}-{matte}-1to1.png',w,h,sheet)
