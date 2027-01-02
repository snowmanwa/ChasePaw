//! ChasePaw v1.3 settings layout, independent of Win32, rendering, caching,
//! application state and settings persistence. All coordinates are in DIPs.
//! The native host scales each edge once, moves existing controls without
//! copying pixels, and repaints the complete affected subtree after layout.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct DipRect { pub x:i32, pub y:i32, pub w:i32, pub h:i32 }
impl DipRect {
    pub const fn new(x:i32,y:i32,w:i32,h:i32)->Self {
        if w<=0 || h<=0 {Self{x:0,y:0,w:0,h:0}} else {Self{x,y,w,h}}
    }
    pub const fn is_empty(self)->bool {self.w<=0 || self.h<=0}
    pub fn right(self)->i32 {self.x.saturating_add(self.w)}
    pub fn bottom(self)->i32 {self.y.saturating_add(self.h)}
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
#[repr(u8)]
pub enum Tab {#[default] Appearance=0, Pointer=1, Interaction=2, Performance=3}
impl Tab {
    pub const ALL:[Self;4]=[Self::Appearance,Self::Pointer,Self::Interaction,Self::Performance];
    pub const fn index(self)->usize {self as usize}
    pub const fn from_index(index:usize)->Option<Self> {match index {0=>Some(Self::Appearance),1=>Some(Self::Pointer),2=>Some(Self::Interaction),3=>Some(Self::Performance),_=>None}}
    pub const fn control_id(self)->i32 {2190+self as i32}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum TextKind {Heading,Label,Note}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct TextItem {pub rect:DipRect,pub zh:&'static str,pub en:&'static str,pub kind:TextKind}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum DynamicField {Opacity,Fps,PrivateMemory,WorkingSet,CacheStatus,RenderMode,PointerPreview,FrameP95,FrameMax,DiskCacheStatus,DiskCacheOverview,CacheCleanupStatus}
#[derive(Debug,Default)]
pub struct PageLayout {
    pub panels:Vec<DipRect>,
    pub controls:Vec<(i32,DipRect)>,
    pub texts:Vec<TextItem>,
    pub dynamic:Vec<(DynamicField,DipRect)>,
    /// Scrollable content height before the native viewport clip is applied.
    pub total:i32,
}
#[derive(Debug,Default)]
pub struct Shell {
    pub compact:bool,
    pub panel:DipRect,
    pub preview_card:DipRect,
    pub pet:DipRect,
    pub cursor:DipRect,
    pub badge:DipRect,
    pub name:DipRect,
    pub info:DipRect,
    pub hint:DipRect,
    /// Optional ChasePaw wordmark, separate from both actual title bar and tabs.
    pub header:DipRect,
    pub footer:DipRect,
    pub dirty:DipRect,
    /// Existing top-level HWND IDs, plus four new page buttons. Every ID occurs
    /// once; footer switches move here rather than creating duplicate controls.
    /// LANGUAGE is the closed field rectangle; the native combo may reserve
    /// extra popup capacity without extending its closed visible geometry.
    pub controls:Vec<(i32,DipRect)>,
}
pub const MIN_CLIENT_WIDTH:i32=320;
pub const MIN_CLIENT_HEIGHT:i32=260;
pub const TAB_FIRST:i32=2190;
pub const TAB_LAST:i32=2193;
const PET_FIRST:i32=2100;
const PET_COUNT:usize=15;
const SIZE_FIRST:i32=2130;
const OPACITY:i32=2150;
const FOOTER_SWITCHES:[i32;3]=[2166,2163,2161]; // enhanced / quiet / sounds, old HWNDs
const LANGUAGE:i32=2170;
const RESET:i32=2171;
const APPLY:i32=2172;
const PREVIEW:i32=2173;
const PAUSE:i32=2174;

fn split_row(area:DipRect,count:usize,gap:i32)->Vec<DipRect> {
    if area.is_empty() || count==0 {return vec![DipRect::default();count]}
    let n=count as i32;
    let gap=gap.max(0).min((area.w-n).max(0)/((n-1).max(1)));
    let usable=(area.w-gap*(n-1)).max(0);
    // Split on exact integer edges, never leave an accumulated rounding error.
    (0..count).map(|i| {
        let i=i as i32;
        let left=usable*i/n;
        let right=usable*(i+1)/n;
        DipRect::new(area.x+left+gap*i,area.y,right-left,area.h)
    }).collect()
}
fn add_controls(out:&mut Vec<(i32,DipRect)>,ids:impl IntoIterator<Item=i32>,rects:impl IntoIterator<Item=DipRect>) {
    out.extend(ids.into_iter().zip(rects));
}
fn bounded_rect(x:i32,y:i32,w:i32,h:i32,bottom:i32)->DipRect {
    if y<0 || y.saturating_add(h)>bottom {DipRect::default()} else {DipRect::new(x,y,w,h)}
}
fn preview_geometry(card:DipRect,compact:bool)->(DipRect,DipRect) {
    if card.is_empty(){return (DipRect::default(),DipRect::default())}
    let pad=if compact{5}else{12};
    let target=if compact{26}else{64};
    let cursor_size=target.min((card.w-2*pad).max(0)/3).min((card.h-2*pad).max(0)/3);
    let pet_space=(card.w-3*pad-cursor_size).max(0);
    let pet_size=pet_space.min((card.h-2*pad).max(0));
    let pet=DipRect::new(card.x+pad+(pet_space-pet_size)/2,card.y+(card.h-pet_size)/2,pet_size,pet_size);
    let cursor=DipRect::new(card.right()-pad-cursor_size,card.y+pad,cursor_size,cursor_size);
    (pet,cursor)
}
pub fn shell_layout(w:i32,h:i32)->Shell {
    // These are logical client dimensions, never a monitor's global position.
    // Bound hostile/invalid dimensions; real HWND clients are far smaller.
    let w=w.clamp(0,16384);let h=h.clamp(0,16384);
    let compact=w<700||h<390;
    let mut q=Shell{compact,..Shell::default()};
    // A minimized/pathologically small client may temporarily have no useful
    // layout. Keep only the panel with valid geometry; don't place controls
    // outside the client or contribute negative dimensions to Win32.
    if w<160||h<180 {q.panel=DipRect::new(0,0,w,h);return q}
    let margin=if compact{12}else{18};
    let inner=(w-2*margin).max(1);
    let one_row_footer=!compact && w>=860;
    let footer_h=if one_row_footer{60}else{86};
    let footer_y=h-footer_h;
    q.footer=DipRect::new(0,footer_y,w,footer_h);
    q.dirty=DipRect::new(margin,footer_y+1,inner,15);
    if one_row_footer{
        let right_end=w-margin;let right_start=right_end-(118+92+76+16);
        let toggle_w=(right_start-margin-12).min(460).max(1);
        let toggles=split_row(DipRect::new(margin,footer_y+18,toggle_w,32),3,8);
        add_controls(&mut q.controls,FOOTER_SWITCHES,toggles);
        q.controls.push((LANGUAGE,DipRect::new(right_start,footer_y+18,118,32)));
        q.controls.push((RESET,DipRect::new(right_start+126,footer_y+18,92,32)));
        q.controls.push((APPLY,DipRect::new(right_end-76,footer_y+18,76,32)));
    }else{
        let toggles=split_row(DipRect::new(margin,footer_y+17,inner.min(470),29),3,6);
        add_controls(&mut q.controls,FOOTER_SWITCHES,toggles);
        let group=inner.min(342);let usable=(group-12).max(0);
        let lang=usable*39/100;let reset=usable*33/100;let apply=usable-lang-reset;
        let gx=w-margin-group;
        q.controls.push((LANGUAGE,DipRect::new(gx,footer_y+51,lang,29)));
        q.controls.push((RESET,DipRect::new(gx+lang+6,footer_y+51,reset,29)));
        q.controls.push((APPLY,DipRect::new(gx+lang+reset+12,footer_y+51,apply,29)));
    }
    let tab_y=8;let tab_h=36;let body_y=tab_y+tab_h+10;let body_bottom=footer_y-8;
    if !compact{
        let gap=16;
        let left_w=((inner-gap)*29/100).clamp(160,300);
        let right_x=margin+left_w+gap;
        let right_w=(w-margin-right_x).max(1);
        q.header=DipRect::new(margin,8,left_w,36);
        add_controls(&mut q.controls,Tab::ALL.map(Tab::control_id),split_row(DipRect::new(right_x,tab_y,right_w,tab_h),4,7));
        q.panel=DipRect::new(right_x,body_y,right_w,(body_bottom-body_y).max(1));
        // Preserve real left preview and useful status at 100-200% DPI.
        let body_h=(body_bottom-body_y).max(1);
        let preview_h=(body_h-160).clamp(64,left_w);
        q.preview_card=bounded_rect(margin,body_y,left_w,preview_h,body_bottom);
        (q.pet,q.cursor)=preview_geometry(q.preview_card,false);
        let badge_y=body_y+preview_h+7;
        q.badge=bounded_rect(margin+6,badge_y,left_w-12,26,body_bottom);
        let action_y=badge_y+33;
        let actions=split_row(bounded_rect(margin,action_y,left_w,32,body_bottom),2,8);
        add_controls(&mut q.controls,[PREVIEW,PAUSE],actions);
        let name_y=action_y+39;
        q.name=bounded_rect(margin+6,name_y,left_w-12,22,body_bottom);
        q.info=bounded_rect(margin,name_y+27,left_w,54,body_bottom);
        q.hint=bounded_rect(margin,name_y+88,left_w,40,body_bottom);
    }else{
        let title_w=if w>=560{122}else{0};
        q.header=DipRect::new(margin,8,title_w,36);
        let tab_x=margin+title_w+if title_w>0{8}else{0};
        let tab_w=(w-margin-tab_x).max(1);
        add_controls(&mut q.controls,Tab::ALL.map(Tab::control_id),split_row(DipRect::new(tab_x,tab_y,tab_w,tab_h),4,5));
        // Compact mode uses a thin preview row instead of an inaccessible
        // miniature left column. At extremely short transient sizes skip it;
        // the scrollable current page still keeps all core controls reachable.
        let preview_h=if h>=320{76}else if h>=250{58}else{0};
        let card_w=if preview_h>=76{82}else{72};
        if preview_h>0 && body_bottom-body_y>=preview_h+24{
            q.preview_card=DipRect::new(margin,body_y,card_w,preview_h);
            (q.pet,q.cursor)=preview_geometry(q.preview_card,true);
            let x=margin+card_w+8;let rw=(w-margin-x).max(1);
            if preview_h>=76{
                q.name=DipRect::new(x,body_y,rw,20);
                q.badge=DipRect::new(x,body_y+22,rw.min(160),22);
                add_controls(&mut q.controls,[PREVIEW,PAUSE],split_row(DipRect::new(x,body_y+47,rw.min(275),29),2,6));
            }else{
                let title=rw*45/100;
                q.name=DipRect::new(x,body_y,title,22);
                q.badge=DipRect::new(x+title+4,body_y,(rw-title-4).max(1),22);
                add_controls(&mut q.controls,[PREVIEW,PAUSE],split_row(DipRect::new(x,body_y+27,rw.min(275),30),2,6));
            }
            let py=body_y+preview_h+7;
            q.panel=DipRect::new(margin,py,inner,(body_bottom-py).max(1));
        }else{
            add_controls(&mut q.controls,[PREVIEW,PAUSE],[DipRect::default();2]);
            q.panel=DipRect::new(margin,body_y,inner,(body_bottom-body_y).max(1));
        }
    }
    q
}

/// Scroll position belongs to each page, not to the HWND or a hidden child.
/// The host still controls native focus transfer and deferred invalidation.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct ScrollOffsets {offsets:[i32;4]}
impl ScrollOffsets {
    pub fn remember(&mut self,tab:Tab,y:i32,total:i32,viewport:i32) {self.offsets[tab.index()]=clamp_scroll(y,total,viewport);}
    pub fn for_page(&self,tab:Tab,total:i32,viewport:i32)->i32 {clamp_scroll(self.offsets[tab.index()],total,viewport)}
}
pub fn clamp_scroll(y:i32,total:i32,viewport:i32)->i32 {y.clamp(0,total.max(0).saturating_sub(viewport.max(0)).max(0))}

fn text(p:&mut PageLayout,rect:DipRect,zh:&'static str,en:&'static str,kind:TextKind){
    p.texts.push(TextItem{rect,zh,en,kind});
}
/// Existing 15 animal cards, three sizes and native opacity trackbar only.
/// Manual light/dark selection was part of the visual prototype, not a shipped
/// application preference. This page truthfully describes system-following.
pub fn appearance_layout(panel_w:i32)->PageLayout {
    let w=panel_w.clamp(1,16384);
    let mut p=PageLayout::default();
    let margin=if w>=160{12}else{6.min((w-1)/2)};
    let section_w=(w-2).max(1);
    let x=margin;let usable=(section_w-margin*2).max(1);
    let cols=if usable>=418{5}else if usable>=228{3}else if usable>=116{2}else{1};
    let rows=(PET_COUNT+cols-1)/cols;
    let card_h=if usable>=510{80}else{88};
    let gap=8;let first_y=8;
    text(&mut p,DipRect::new(x,first_y+9,usable,27),"动物外观","Animal appearance",TextKind::Heading);
    let start_y=first_y+43;
    for row in 0..rows{
        let rr=split_row(DipRect::new(x,start_y+row as i32*(card_h+gap),usable,card_h),cols,gap);
        for(col,r)in rr.into_iter().enumerate(){let i=row*cols+col;if i<PET_COUNT{p.controls.push((PET_FIRST+i as i32,r));}}
    }
    let end_cards=start_y+rows as i32*(card_h+gap)-gap;
    let note_h=if usable>=230{24}else{35};
    text(&mut p,DipRect::new(x,end_cards+6,usable,note_h),"点击动物卡片即可即时切换","Select any pet; changes apply immediately.",TextKind::Note);
    let first_bottom=end_cards+6+note_h+10;
    p.panels.push(DipRect::new(0,first_y,section_w,first_bottom-first_y));
    let y=first_bottom+12;
    text(&mut p,DipRect::new(x,y+9,usable,27),"显示设置","Display settings",TextKind::Heading);
    let mut row_y=y+44;
    // At desktop widths use the visual prototype's label/control two-column
    // rows. In a narrow pane stack labels; tiny widths also stack size buttons.
    if usable>=396 {
        let label_w=((usable*30/100).clamp(108,170)).min(usable-150);
        let control_x=x+label_w+10;let control_w=usable-label_w-10;
        text(&mut p,DipRect::new(x,row_y,label_w,32),"宠物尺寸","Pet size",TextKind::Label);
        add_controls(&mut p.controls,SIZE_FIRST..SIZE_FIRST+3,split_row(DipRect::new(control_x,row_y,control_w,32),3,5));
        row_y+=44;
        text(&mut p,DipRect::new(x,row_y,label_w,32),"透明度","Opacity",TextKind::Label);
        let value_w=45;let range_w=(control_w-value_w-8).max(1);
        p.controls.push((OPACITY,DipRect::new(control_x,row_y,range_w,32)));
        p.dynamic.push((DynamicField::Opacity,DipRect::new(control_x+range_w+8,row_y,value_w,32)));
        row_y+=44;
        text(&mut p,DipRect::new(x,row_y,label_w,32),"界面主题","Window theme",TextKind::Label);
        text(&mut p,DipRect::new(control_x,row_y,control_w,32),"跟随 Windows 系统明暗设置","Follows Windows light/dark setting",TextKind::Note);
        row_y+=38;
    }else{
        text(&mut p,DipRect::new(x,row_y,usable,23),"宠物尺寸","Pet size",TextKind::Label);
        row_y+=26;
        if usable>=150 {add_controls(&mut p.controls,SIZE_FIRST..SIZE_FIRST+3,split_row(DipRect::new(x,row_y,usable,34),3,5));row_y+=44;}
        else{for i in 0..3{p.controls.push((SIZE_FIRST+i,DipRect::new(x,row_y,usable,32)));row_y+=38;}row_y+=6;}
        text(&mut p,DipRect::new(x,row_y,usable,23),"透明度","Opacity",TextKind::Label);row_y+=26;
        if usable>=118{
            p.controls.push((OPACITY,DipRect::new(x,row_y,usable-50,32)));
            p.dynamic.push((DynamicField::Opacity,DipRect::new(x+usable-45,row_y,45,32)));
            row_y+=44;
        }else{
            p.controls.push((OPACITY,DipRect::new(x,row_y,usable,32)));row_y+=34;
            p.dynamic.push((DynamicField::Opacity,DipRect::new(x,row_y,usable,24)));row_y+=31;
        }
        text(&mut p,DipRect::new(x,row_y,usable,22),"界面主题","Window theme",TextKind::Label);row_y+=23;
        let hh=if usable>=235{27}else{42};
        text(&mut p,DipRect::new(x,row_y,usable,hh),"跟随 Windows 系统明暗设置","Follows Windows light/dark setting",TextKind::Note);
        row_y+=hh+8;
    }
    let second_bottom=row_y+6;
    p.panels.push(DipRect::new(0,y,section_w,second_bottom-y));
    p.total=second_bottom+10;
    p
}

#[cfg(test)]mod tests{
    use super::*;
    fn inside(q:DipRect,w:i32,h:i32)->bool {q.is_empty()||(q.x>=0&&q.y>=0&&q.right()<=w&&q.bottom()<=h)}
    fn overlaps(a:DipRect,b:DipRect)->bool {!a.is_empty()&&!b.is_empty()&&a.x<b.right()&&b.x<a.right()&&a.y<b.bottom()&&b.y<a.bottom()}
    fn contains(a:DipRect,b:DipRect)->bool {b.is_empty()||(!a.is_empty()&&b.x>=a.x&&b.y>=a.y&&b.right()<=a.right()&&b.bottom()<=a.bottom())}
    fn scaled(q:DipRect,dpi:i32)->DipRect{
        let f=|n:i32|((i64::from(n)*i64::from(dpi)+48)/96)as i32;
        DipRect::new(f(q.x),f(q.y),f(q.right())-f(q.x),f(q.bottom())-f(q.y))
    }
    #[test]fn shell_controls_and_regions_are_bounded_and_disjoint_at_100_to_200_percent(){
        for w in [160,240,320,360,480,560,699,700,760,859,860,920,1020,1280,1920]{
            for h in [180,220,250,260,319,320,389,390,480,680,780,1080]{
                let q=shell_layout(w,h);
                assert!(!q.panel.is_empty(),"no viewport {w}x{h}");
                let all=[q.panel,q.header,q.preview_card,q.pet,q.cursor,q.badge,q.name,q.info,q.hint,q.footer,q.dirty];
                for dpi in [96,120,144,168,192] {
                    let outer=scaled(DipRect::new(0,0,w,h),dpi);
                    for r in all {assert!(inside(scaled(r,dpi),outer.w,outer.h),"outside {w}x{h}@{dpi}: {r:?}");}
                    assert!(!overlaps(q.panel,q.preview_card)&&!overlaps(q.panel,q.footer)&&!overlaps(q.header,q.panel));
                    assert!(contains(q.preview_card,q.pet)&&contains(q.preview_card,q.cursor)&&!overlaps(q.pet,q.cursor));
                    let mut ids=std::collections::BTreeSet::new();
                    for (i,(id,r)) in q.controls.iter().enumerate(){
                        let r=scaled(*r,dpi);
                        assert!(ids.insert(*id),"duplicate control {id}");
                        assert!(inside(r,outer.w,outer.h),"control {id} outside {w}x{h}@{dpi}");
                        assert!(!overlaps(r,scaled(q.panel,dpi))&&!overlaps(r,scaled(q.header,dpi))&&!overlaps(r,scaled(q.preview_card,dpi)));
                        for (other,z) in q.controls.iter().skip(i+1){assert!(!overlaps(r,scaled(*z,dpi)),"overlap {id}/{other} {w}x{h}@{dpi}");}
                        if *id==PREVIEW||*id==PAUSE{
                            for o in [q.badge,q.name,q.info,q.hint] {assert!(!overlaps(r,scaled(o,dpi)));}
                        }
                    }
                    for id in FOOTER_SWITCHES.into_iter().chain([LANGUAGE,RESET,APPLY]) {
                        let r=q.controls.iter().find(|(i,_)|*i==id).unwrap().1;
                        assert!(contains(q.footer,r));
                        assert!(!overlaps(q.dirty,r));
                    }
                    for tab in Tab::ALL {assert!(!q.controls.iter().find(|(id,_)|*id==tab.control_id()).unwrap().1.is_empty());}
                }
                if w>=MIN_CLIENT_WIDTH&&h>=MIN_CLIENT_HEIGHT {
                    assert!(q.panel.h>=44,"scrollable viewport too short {w}x{h}: {:?}",q.panel);
                    assert!(!q.preview_card.is_empty(),"preview missing {w}x{h}");
                    for id in [PREVIEW,PAUSE]{assert!(!q.controls.iter().find(|(i,_)|*i==id).unwrap().1.is_empty());}
                }
            }
        }
    }
    #[test]fn desktop_uses_29_71_content_split_and_15_cards_in_five_columns(){
        let q=shell_layout(1020,680);assert!(!q.compact);
        let content=q.preview_card.w+q.panel.w;
        assert!((q.preview_card.w*100/content-29).abs()<=1);
        let p=appearance_layout(q.panel.w-16); // allow native vertical scrollbar
        let cards=p.controls.iter().filter(|(id,_)|(*id-PET_FIRST)>=0&&(*id-PET_FIRST)<PET_COUNT as i32).collect::<Vec<_>>();
        assert_eq!(cards.len(),15);
        assert_eq!(cards.iter().map(|(_,r)|r.y).collect::<std::collections::BTreeSet<_>>().len(),3);
        assert_eq!(cards.iter().map(|(_,r)|r.x).collect::<std::collections::BTreeSet<_>>().len(),5);
    }
    #[test]fn every_appearance_control_is_unique_and_inside_the_scroll_content(){
        for w in [64,80,118,160,220,270,296,320,439,440,460,500,600,684,1000,1920] {
            let p=appearance_layout(w);assert_eq!(p.controls.len(),19);
            let actual=p.controls.iter().map(|(id,_)|*id).collect::<std::collections::BTreeSet<_>>();
            let expected=(PET_FIRST..PET_FIRST+PET_COUNT as i32).chain(SIZE_FIRST..SIZE_FIRST+3).chain([OPACITY]).collect::<std::collections::BTreeSet<_>>();
            assert_eq!(actual,expected);
            for dpi in [96,120,144,168,192]{
                let outer=scaled(DipRect::new(0,0,w,p.total),dpi);
                for panel in &p.panels {assert!(inside(scaled(*panel,dpi),outer.w,outer.h));}
                let items=p.controls.iter().map(|(_,r)|*r).chain(p.texts.iter().map(|t|t.rect)).chain(p.dynamic.iter().map(|(_,r)|*r)).map(|r|scaled(r,dpi)).collect::<Vec<_>>();
                for (i,a) in items.iter().enumerate(){
                  assert!(!a.is_empty()&&inside(*a,outer.w,outer.h),"item out of bounds at {w}@{dpi}: {a:?}");
                  assert!(p.panels.iter().any(|r|contains(scaled(*r,dpi),*a)));
                  for b in items.iter().skip(i+1){assert!(!overlaps(*a,*b),"page overlap {w}@{dpi}: {a:?}/{b:?}");}
                }
            }
        }
    }
    #[test]fn page_scroll_offsets_are_independent_and_clamp_after_resize(){
        let mut s=ScrollOffsets::default();for tab in Tab::ALL{assert_eq!(Tab::from_index(tab.index()),Some(tab));s.remember(tab,100+tab.index()as i32*100,1200,300);}
        assert_eq!(Tab::from_index(4),None);assert_eq!(s.for_page(Tab::Pointer,300,240),60);
        assert_eq!(s.for_page(Tab::Pointer,1200,300),200);assert_eq!(s.for_page(Tab::Performance,1200,300),400);
        s.remember(Tab::Appearance,-1,300,500);assert_eq!(s.for_page(Tab::Appearance,800,100),0);
    }
}
