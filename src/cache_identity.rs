//! Canonical production bake identities. Pool offsets and unrelated skins
//! are deliberately not hashed; renderer/ABI changes invalidate all keys.
use std::sync::OnceLock;
use sha2::{Digest,Sha256};
use serde_json::Value;
use crate::{animals_gen,clip_index,m2::{embedded,eval,pack::Pack}};

pub(crate) const RENDERER_SHA:&str=env!("CHASEPAW_BAKE_RENDERER_SHA");
// Explicitly reviewed legacy v9 pixel contract: known official asset and
// renderer source/dependency closure. A future renderer or different old
// asset never becomes compatible just because its path/header looks right.
const LEGACY_RENDERER_SHA:&str="d377aa16b93ae19b88a9a2b5ce20ad04ea5574045e58c4703030c23bb91fbe69";
const LEGACY_NATIVE_SHA:&str="e4db23a954f2b85dc2ac1a560b8c4c35f86a5e4f72a5b94b49a6aebc622ebeed";
const LEGACY_PACK_SHA:&str="ee308dd4f1e6eba407d1772a8059b5c6f21d306ec557a9655b1f90bc3854894f";

fn legacy_renderer_compatible()->bool{
    RENDERER_SHA==LEGACY_RENDERER_SHA&&env!("CHASEPAW_LEGACY_NATIVE_SHA")==LEGACY_NATIVE_SHA&&embedded::EMBEDDED_PACK_SHA256==LEGACY_PACK_SHA
}
// Old demand records and old complete packs did not identify the producer
// renderer. A matching v9 asset namespace alone cannot prove pixel identity.
// Preserve unverified files unchanged. New verified allowlist entries require
// exact whole-file SHA from a certified current-renderer native comparison.
pub(crate) fn legacy_compatible()->bool{false}
pub(crate) fn legacy_full_sha(coat:u8,scale_bits:u64)->Option<&'static str>{
    if !legacy_renderer_compatible(){return None}
    // (native architecture, coat, exact scale bits, whole v9 pack SHA-256).
    // No historical producer is yet certified against every current pixel.
    const VERIFIED:&[(&str,u8,u64,&str)]=&[];
    VERIFIED.iter().find(|&&(arch,c,sc,_)|arch==std::env::consts::ARCH&&c==coat&&sc==scale_bits).map(|row|row.3)
}
struct Hash(Sha256);
impl Hash{
    fn new()->Self{Self(Sha256::new())}
    fn field(&mut self,b:&[u8]){self.0.update((b.len() as u64).to_le_bytes());self.0.update(b);}
    fn string(&mut self,s:&str){self.field(s.as_bytes());}
    fn n(&mut self,n:u64){self.field(&n.to_le_bytes());}
    fn f32(&mut self,f:f32){self.field(&f.to_bits().to_le_bytes());}
    fn f64(&mut self,f:f64){self.n(f.to_bits());}
    fn json(&mut self,v:Option<&Value>){
        match v{
            None=>self.string("none"),
            Some(Value::Null)=>self.string("null"),
            Some(Value::Bool(b))=>{self.string("bool");self.n(*b as u64);}
            Some(Value::Number(n))=>{self.string("number");self.string(&n.to_string());}
            Some(Value::String(s))=>{self.string("string");self.string(s);}
            Some(Value::Array(a))=>{self.string("array");self.n(a.len()as u64);for x in a{self.json(Some(x));}}
            Some(Value::Object(o))=>{self.string("object");self.n(o.len()as u64);let mut keys:Vec<_>=o.keys().collect();keys.sort_unstable();for k in keys{self.string(k);self.json(o.get(k));}}
        }
    }
    fn hex(self)->String{format!("{:x}",self.0.finalize())}
}
// Serialize logical generated data per skin rather than source text or struct
// memory. Exhaustive destructuring makes a new schema field a compiler error.
#[allow(non_snake_case)]
fn native_fields(h:&mut Hash,n:&animals_gen::SkinDef){
    use crate::rig_engine::{AnimalSpec,ColorSpec};
    let animals_gen::SkinDef{key,title,rig,animal,coat,owner,family,animalScale,jsHooks,spec}=*n;
    for label in [key,title,rig,animal,coat,owner,family]{h.string(label);}
    h.f64(animalScale);h.n(jsHooks as u64);
    let AnimalSpec{
        skull,thigh,shin,upper,fore,tailN,tailLen,tailR0,tailR1,outline,eyeAz,eyeEl,eyeR,eyeW,spinEl,spinR,spokeL,spokeW,
        pelvisR,midR,chestR,neckR,frontR,backR,pawR,footR,earMelt,headScale,headPull,word,kind,scale,eyes,mouth,earLoose,bubble,
        limbDefinition,legSegments,floorBridges,pupilCloseAt,colors
    }=spec;
    for v in [skull.x,skull.y,skull.z,thigh,shin,upper,fore,tailN,tailLen,tailR0,tailR1,outline,eyeAz,eyeEl,eyeR,eyeW,spinEl,spinR,spokeL,spokeW,pawR,earMelt,headScale,headPull,scale,bubble,limbDefinition,legSegments,pupilCloseAt]{h.f64(v);}
    for pair in [pelvisR,midR,chestR,neckR,frontR,backR[0],backR[1]]{for v in pair{h.f64(v);}}
    for v in footR{h.f64(v);}h.string(word);h.string(kind);
    for flag in [eyes,mouth,earLoose,floorBridges]{h.n(flag as u64);}
    let ColorSpec{fur,rim,eye,lid,mouth,sticker,ink,hasPupil,pupil,spin0,spin1,hasStripe,stripe,socks,ear,tan,cream,pink,light,nose,tongue,back,tip}=colors;
    for v in [fur,rim,eye,lid,mouth,sticker,ink,pupil,spin0,spin1,stripe,ear,tan,cream,pink,light,nose,tongue,back,tip]{h.n(v as u64);}
    for flag in [hasPupil,hasStripe,socks]{h.n(flag as u64);}
}
fn digest(pack:&Pack,coat:u8)->Result<String,String>{
    let key=clip_index::SKIN_KEYS.get(coat as usize).ok_or("invalid cache coat")?;
    let idx=animals_gen::skin_at(coat as usize).ok_or("missing cache native skin")?;
    let named=animals_gen::find_skin(key).ok_or("missing cache named native skin")?;
    if !std::ptr::eq(idx,named){return Err("generated skin selector mismatch".into())}
    digest_with_native(pack,coat,idx)
}
fn digest_with_native(pack:&Pack,coat:u8,native:&animals_gen::SkinDef)->Result<String,String>{
    let key=clip_index::SKIN_KEYS.get(coat as usize).ok_or("invalid cache coat")?;
    let skin=pack.skin(key).ok_or("missing cache skin")?;
    if native.key!=skin.key.as_str()||native.family!=skin.hook_family.as_str(){return Err("cache native skin identity mismatch".into())}
    let mut h=Hash::new();
    h.string("ChasePaw-production-animal-cache-v10-1");
    h.string(RENDERER_SHA);
    h.string(std::env::consts::ARCH);
    h.n(pack.minor as u64);h.n(coat as u64);
    for s in [&skin.key,&skin.rig,&skin.animal,&skin.coat,&skin.family,&skin.hook_family,&skin.owner]{h.string(s);}
    h.f64(skin.animal_scale);native_fields(&mut h,native);
    // These are the exact spec records PreparedProduction consumes.
    h.json(pack.animal_spec(skin));h.json(pack.coat_spec(skin));
    // VM capability operands 0x5f index the global table. Hash resolved
    // capability identity/version and this skin's declared references,
    // not raw pool offsets or unrelated capabilities of another animal.
    let mut caps:Vec<_>=pack.capabilities_for(skin).iter().collect();
    caps.sort_unstable();h.n(caps.len() as u64);
    for id in caps{let c=pack.capabilities.iter().find(|c|&c.id==id).ok_or("cache capability reference missing")?;h.string(&c.id);h.n(c.version as u64);}
    let hooks=eval::hooks_for(pack,skin);h.n(hooks.len() as u64);
    for program in hooks{
        h.string(&program.name);h.string(&program.kind);h.n(program.step_limit as u64);
        h.n(program.instructions.len() as u64);
        for ins in &program.instructions{
            h.n(ins.opcode as u64);
            if ins.opcode==0x5f{let c=pack.capabilities.get(ins.operand as usize).ok_or("cache CCIR capability missing")?;h.string(&c.id);h.n(c.version as u64);}
            else{h.n(ins.operand as u64);}
            h.f64(ins.imm);
        }
    }
    // Exactly the host-selected classic/rest clips in canonical numeric order.
    // Yarn 16/17 is generated by shared renderer code and included via SHA.
    for clip in clip_index::ALL_CLIPS{
        let kind=clip as u32;
        if matches!(kind,16|17)||kind>=18&&!clip_index::supports_rest_cycle(coat){continue}
        h.n(kind as u64);
        let name=clip_index::clip_contract(kind).name;
        let Some(c)=pack.clip(skin,name)else{if kind<16{return Err("cache classic clip missing".into())}h.n(0);continue};
        h.n(1);h.string(&c.id);h.n(c.frame_count as u64);h.f64(c.duration);h.n(c.looped as u64);
        let contract=pack.contracts.get(c.contract_index).ok_or("cache contract missing")?;
        for v in [&contract.id,&contract.role,&contract.placement,&contract.gait_family,&contract.transition]{h.string(v);}
        h.n(contract.version as u64);
        let end=c.frame_start.checked_add(c.frame_count).ok_or("cache frame range overflow")?;
        let rows=pack.frames.get(c.frame_start..end).ok_or("cache frame range invalid")?;
        for f in rows{
            for v in f.pose{h.f32(v);}
            h.f32(f.board);h.f32(f.height);h.f32(f.fold);
            if f.tail_index<0{h.n(0);}else{
                h.n(1);let tail=pack.tails.get(f.tail_index as usize).ok_or("cache tail reference invalid")?;
                for &v in tail{h.f32(v);}
            }
        }
    }
    Ok(h.hex())
}

static DIGESTS:OnceLock<Result<Vec<String>,String>>=OnceLock::new();
fn all(pack:&Pack)->Result<Vec<String>,String>{(0..15).map(|c|digest(pack,c)).collect()}
pub(crate) fn initialize(pack:&Pack)->Result<(),String>{
    DIGESTS.get_or_init(||all(pack)).as_ref().map(|_|()).map_err(Clone::clone)
}
pub(crate) fn asset_digest(coat:u8)->Result<&'static str,String>{
    let list=DIGESTS.get_or_init(||embedded::embedded_pack().and_then(|p|all(&p))).as_ref().map_err(Clone::clone)?;
    list.get(coat as usize).map(String::as_str).ok_or_else(||"invalid cache coat".into())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn independent_spec_changes_and_pool_relocation(){
        let original=embedded::embedded_pack().unwrap();
        let before=all(&original).unwrap();
        let mut changed=(*original).clone();
        changed.specs.as_mut().unwrap()["skinSpecs"]["calico"]["coat"]["fur"]=Value::String("#234567FF".into());
        let after=all(&changed).unwrap();
        assert_eq!(before.iter().zip(&after).enumerate().filter_map(|(i,(a,b))|(a!=b).then_some(i)).collect::<Vec<_>>(),vec![2]);
        let mut moved=(*original).clone();
        let skin=moved.skin("black").unwrap();
        let cidx=skin.clip_start;
        let c=&moved.clips[cidx];
        let frames=moved.frames[c.frame_start..c.frame_start+c.frame_count].to_vec();
        moved.clips[cidx].frame_start=moved.frames.len();moved.frames.extend(frames);
        assert_eq!(all(&moved).unwrap(),before);
        let mut reordered=(*original).clone();
        let n=reordered.capabilities.len();
        reordered.capabilities.reverse();
        for program in &mut reordered.hooks{for i in &mut program.instructions{if i.opcode==0x5f{i.operand=(n-1-i.operand as usize)as u32;}}}
        assert_eq!(all(&reordered).unwrap(),before);

        let mut generated=animals_gen::all_skins().to_vec();
        generated[2].spec.colors.fur^=0x010203;
        let after=(0..15).map(|i|digest_with_native(&original,i,&generated[i as usize])).collect::<Result<Vec<_>,_>>().unwrap();
        assert_eq!(before.iter().zip(&after).enumerate().filter_map(|(i,(a,b))|(a!=b).then_some(i)).collect::<Vec<_>>(),vec![2]);
    }
}
