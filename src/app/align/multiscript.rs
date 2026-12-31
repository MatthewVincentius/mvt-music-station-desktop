/// Comparison-only Hangul romanization and conservative timing alignment.
/// This module never changes lyrics, displayed spelling, or phonetic annotations.
const ONSET: [&str; 19] = ["g","kk","n","d","tt","r","m","b","pp","s","ss","","j","jj","ch","k","t","p","h"];
const VOWEL: [&str; 21] = ["a","ae","ya","yae","eo","e","yeo","ye","o","wa","wae","oe","yo","u","wo","we","wi","yu","eu","ui","i"];
// Orthographic consonants first; use a second final-pronunciation view for
// conventional romanizations. This is not a pronunciation or display engine.
const FINAL: [&str; 28] = ["","g","kk","gs","n","nj","nh","d","l","lg","lm","lb","ls","lt","lp","lh","m","b","bs","s","ss","ng","j","ch","k","t","p","h"];
const SOUND: [&str; 28] = ["","k","k","k","n","n","n","t","l","k","m","l","l","l","p","l","m","p","p","t","t","ng","t","t","k","t","p","t"];
pub(crate) fn hangul(s:&str)->bool { s.chars().any(|c| matches!(c as u32,0xac00..=0xd7a3)) }
pub(crate) fn korean_markers<'a>(lines:impl Iterator<Item=&'a str>)->bool {
    let mut found=std::collections::HashSet::new();
    for line in lines {
        for word in line.split(|c:char| !c.is_ascii_alphabetic()) {
            let word=word.to_ascii_lowercase();
            if matches!(word.as_str(),"annyeong"|"geureom"|"geurae"|"jeongmal"|"naneun"|"neoneun"|"sarang"|"eotteoke"|"eotteohge"|"geureoke"|"geureohge"|"yeogiseo"|"oneul"|"naega"|"nega"|"gwenchana"|"gwaenchana"|"mianhae"|"hamkke"|"jigeum"|"eonjena"|"gajima"|"geudae"|"maeum"|"eopseo"|"eobseo"|"isseo"|"itda"|"chingu"|"haengbok") {
                found.insert(word);
            }
        }
    }
    found.len()>=3
}
#[derive(Clone,Copy)]
enum View { Native, Orthographic, Sound }
fn normalized(s:&str,view:View)->Vec<char> {
    let mut out=vec![];
    for c in s.chars() {
        let code=c as u32;
        if !matches!(view,View::Native) && (0xac00..=0xd7a3).contains(&code) {
            let n=(code-0xac00) as usize;
            out.extend(ONSET[n/588].chars());
            out.extend(VOWEL[(n%588)/28].chars());
            out.extend(match view {View::Sound=>SOUND[n%28],_=>FINAL[n%28]}.chars());
        } else if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        }
    }
    out
}
#[derive(Debug,Clone)]
pub(crate) struct Piece { pub text:String, pub start:f64, pub end:f64 }
/// Use coherent whole-segment text if token byte splitting corrupts Unicode.
/// Confidence is aggregate token evidence, not a claim that each syllable is exact.
pub(crate) fn complete_piece(text:&str,start:f64,end:f64,base:f64,confidence:f64)->Option<Piece>{
    if !start.is_finite()||!end.is_finite()||!base.is_finite()||start<0.||end<=start||end>10.1
        ||base<0.||!confidence.is_finite()||confidence<0.35||confidence>1.0
        ||text.contains('\u{fffd}')||text.chars().filter(|c|c.is_alphanumeric()).count()<3
        ||text.chars().count()>240 {
        return None
    }
    Some(Piece{text:text.to_owned(),start:base+start,end:base+end})
}
#[derive(Debug,Clone,Copy)]
pub(crate) struct Timing {pub start:Option<f64>,pub end:Option<f64>}
#[derive(Clone,Copy,Debug)]
struct Hit{line:usize, time:f64}
#[derive(Clone,Copy,Debug)]
pub(crate) struct Evidence {pub anchors:usize,pub total:usize,pub method:&'static str}
fn series(pieces:&[Piece],view:View)->Vec<(char,f64,bool)> {
    let mut heard=vec![];
    for p in pieces {
        let chars=normalized(&p.text,view);
        let count=chars.len();
        for (i,c) in chars.into_iter().enumerate() {
            let t=p.start+(p.end-p.start)*i as f64/count as f64;
            // Only a verified segment/token start is an onset candidate.
            // Interior characters retain order but cannot manufacture an
            // early line start from a linear interpolation.
            if heard.last().is_none_or(|&(_,prev,_)|t>=prev) {heard.push((c,t,i==0));}
        }
    }
    heard
}
fn anchors(lines:&[&str],pieces:&[Piece],view:View)->Vec<Hit> {
    use std::collections::HashMap;
    let heard=series(pieces,view);
    let mut index:HashMap<[char;3],Vec<usize>>=HashMap::new();
    for (i,w) in heard.windows(3).enumerate() {index.entry([w[0].0,w[1].0,w[2].0]).or_default().push(i);}
    let mut hits=vec![];
    let mut unique=HashMap::<Vec<char>,usize>::new();
    let normalized_lines:Vec<_>=lines.iter().map(|s| normalized(s,view)).collect();
    for l in &normalized_lines {*unique.entry(l.clone()).or_default()+=1;}
    for (line,l) in normalized_lines.iter().enumerate() {
        // Never anchor on a repeated chorus, or a short ubiquitous word.
        let min=if matches!(view,View::Native) && l.iter().any(|c|matches!(*c as u32,0x3040..=0x30ff|0x4e00..=0x9fff|0xac00..=0xd7a3)){4}else{7};
        if !(min..=180).contains(&l.len()) || unique[l]!=1 {continue}
        let Some(positions)=index.get(&[l[0],l[1],l[2]]) else {continue};
        let mut candidates=vec![];
        if positions.len()>1000{continue}
        for &i in positions {
            let Some(window)=heard.get(i..i+l.len()) else {continue};
            if !window[0].2||window.last().unwrap().1-window[0].1>10.0 {continue}
            if window.iter().zip(l).all(|((c,_,_),q)|c==q) {
                let t=window[0].1;
                if candidates.last().is_none_or(|prev:&f64|(t-*prev).abs()>0.7){candidates.push(t);}
            }
        }
        if candidates.len()==1 {hits.push(Hit{line,time:candidates[0]});}
    }
    // Find strongest ordered subset. A crossing indicates conflicting
    // evidence; never use it to force an arbitrary timestamp.
    let mut dp=vec![1usize;hits.len()];let mut previous=vec![None;hits.len()];
    for i in 0..hits.len(){for j in 0..i {
        if hits[i].time>hits[j].time+0.4 && dp[j]+1>dp[i] {dp[i]=dp[j]+1;previous[i]=Some(j);}
    }}
    let mut chain=vec![];
    if let Some((mut i,_))=dp.iter().enumerate().max_by_key(|(_,v)|*v) {
        loop{chain.push(hits[i]);if let Some(j)=previous[i]{i=j}else{break}}
    }
    chain.reverse();
    // Reject substantial contradictory anchors rather than accepting a
    // coincidental ordered subset.
    if chain.len()*4<hits.len()*3 {chain.clear();}
    chain
}
fn valid(t:&[Timing],duration:f64)->bool {
    let mut prev=-1.;
    for cue in t {
        let Some(start)=cue.start else {if cue.end.is_some(){return false}continue};
        if !start.is_finite()||start<0.||start>=duration||start<=prev {return false}
        if cue.end.is_some_and(|e|!e.is_finite()||e<=start||e>duration){return false}
        prev=start;
    }
    for i in 0..t.len() {
        if let Some(end)=t[i].end {
            if t[i+1..].iter().find_map(|x|x.start).is_some_and(|next|end>next+0.01){return false}
        }
    }
    true
}
/// All-or-nothing timestamp proposals. A coherent shift needs several unique
/// ordered anchors separated over time. Otherwise require dense anchored
/// coverage, interpolation only between close neighbors, no deletion of
/// existing valid timestamps. On failure callers keep previous data intact.
pub(crate) fn propose(lines:&[&str],old:&[Timing],pieces:&[Piece],duration:f64)->std::result::Result<(Vec<Timing>,Evidence),Evidence> {
    let total=lines.iter().filter(|l|!l.trim().is_empty()).count();
    let mut best=vec![];
    let mut method="none";
    for (view,name) in [(View::Native,"native"),(View::Orthographic,"korean-orthographic"),(View::Sound,"korean-sound")] {
        let h=anchors(lines,pieces,view);
        if h.len()>best.len(){best=h;method=name;}
    }
    let evidence=Evidence{anchors:best.len(),total,method};
    if total<3||best.len()<3||best.len()*4<total||lines.len()!=old.len()||!duration.is_finite()||duration<=1. {return Err(evidence)}
    let spread=best.last().unwrap().time-best.first().unwrap().time;
    if spread<6. {return Err(evidence)}
    let all_timed=lines.iter().zip(old).all(|(l,t)|l.trim().is_empty()||t.start.is_some());
    let mut shift:Vec<_>=best.iter().filter_map(|h|old[h.line].start.map(|t|h.time-t)).collect();
    if all_timed&&valid(old,duration)&&shift.len()==best.len() {
        shift.sort_by(f64::total_cmp);
        let median=shift[shift.len()/2];
        // Coherent shift across independent cues, never infer from one line.
        if shift.iter().all(|s|(s-median).abs()<=0.65) {
            let mut next=old.to_vec();
            if median.abs()>0.35 {
                for cue in &mut next{
                    cue.start=cue.start.map(|t|t+median);
                    cue.end=cue.end.map(|t|t+median);
                }
            }
            if valid(&next,duration){return Ok((next,Evidence{method:"verified-global-shift",..evidence}))}
        }
    }
    if best.len()*4<total*3 {return Err(evidence)}
    let mut next=vec![Timing{start:None,end:None};old.len()];
    for h in &best {next[h.line].start=Some(h.time);}
    // Nonuniform correction requires independent onset evidence for
    // every nonempty row. Only a coherent verified global shift above
    // may carry a cue without an observed onset.
    // Don't destroy previously timed cues or falsely advertise complete sync.
    if next.iter().zip(lines).any(|(t,l)|!l.trim().is_empty()&&t.start.is_none()) {return Err(evidence)}
    // Timed blank rows are real silence boundaries, not interpolation
    // targets. Preserve them only if adjacent independent vocal anchors
    // agree on the local shift; otherwise reject this nonuniform rewrite.
    for i in 0..lines.len() {
        if !lines[i].trim().is_empty(){continue}
        let Some(gap)=old[i].start else {continue};
        let a=best.iter().rev().find(|h|h.line<i);
        let b=best.iter().find(|h|h.line>i);
        let (Some(a),Some(b))=(a,b) else{return Err(evidence)};
        let (Some(old_a),Some(old_b))=(old[a.line].start,old[b.line].start) else{return Err(evidence)};
        let (da,db)=(a.time-old_a,b.time-old_b);
        if (da-db).abs()>0.65{return Err(evidence)}
        let shift=(da+db)/2.;
        let t=gap+shift;
        if t<=a.time||t>=b.time{return Err(evidence)}
        next[i].start=Some(t);
        next[i].end=old[i].end.map(|e|e+shift);
    }
    for i in 0..next.len() {
        if let Some(t)=next[i].start {
            let limit=next[i+1..].iter().find_map(|c|c.start).unwrap_or(duration);
            // Keep an existing explicit vocal end relative to the newly
            // verified start; do not manufacture an end for unknown silence.
            if let (Some(old_start),Some(old_end))=(old[i].start,old[i].end){
                let end=(old_end+(t-old_start)).min(limit);
                if !end.is_finite()||end<=t{return Err(evidence)}
                next[i].end=Some(end);
            }
        }
    }
    if !valid(&next,duration){return Err(evidence)}
    Ok((next,evidence))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn piece(s:&str,t:f64)->Piece{Piece{text:s.into(),start:t,end:t+1.}}
    fn cue(t:f64)->Timing{Timing{start:Some(t),end:Some(t+1.)}}
    #[test]
    fn korean_romaji_matches_native_and_corrects_large_offset(){
        let l=["oneul haneul","jigeum yeogi","hamkke geotja","one more step"];
        let p=[piece("오늘 하늘",11.),piece("지금 여기",15.),piece("함께 걷자",20.),piece("one more step",24.)];
        // Standard final consonants are approximate; three independent exact
        // anchors suffice to verify the single shift including mixed English.
        let old=[cue(1.),cue(5.),cue(10.),cue(14.)];
        let (t,e)=propose(&l,&old,&p,30.).unwrap();
        assert!(e.anchors>=3);assert_eq!(t[0].start,Some(11.));assert_eq!(t[3].end,Some(25.));
        assert!(korean_markers(l.iter().copied()));
    }
    #[test]
    fn hangul_native_and_nonuniform_timing(){
        let l=["파란 작은 별","오늘 새 거리","하얀 작은 문","푸른 작은 길"];
        let p=[piece(l[0],3.),piece(l[1],6.),piece(l[2],10.),piece(l[3],16.)];
        let old=[cue(1.),cue(2.),cue(3.),cue(4.)];
        let (t,e)=propose(&l,&old,&p,23.).unwrap();
        assert_eq!(e.anchors,4);assert_eq!(t.iter().map(|x|x.start.unwrap()).collect::<Vec<_>>(),vec![3.,6.,10.,16.]);
    }
    #[test]
    fn weak_and_repeated_matches_do_not_change_existing_times(){
        let l=["oneul haneul","jigeum yeogi","hamkke geotja","one more step"];
        let p=[piece("오늘 하늘",11.),piece("오늘 하늘",15.),piece("지금 여기",20.)];
        let old=[cue(1.),cue(5.),cue(10.),cue(14.)];
        assert!(propose(&l,&old,&p,30.).is_err());
        assert_eq!(old[0].start,Some(1.));
    }
    #[test]
    fn whole_segment_fallback_checks_text_and_bounds(){
        let p=complete_piece("今日の空",1.,2.4,10.,0.75).unwrap();
        assert_eq!((p.start,p.end),(11.,12.4));
        // Token-level replacement characters must never become match evidence.
        assert!(complete_piece("今日\u{fffd}空",1.,2.4,10.,0.75).is_none());
        assert!(complete_piece("오늘 하늘",1.,11.,10.,0.75).is_none());
        assert!(complete_piece("오늘 하늘",1.,2.4,10.,0.20).is_none());
    }
    #[test]
    fn japanese_native_and_romaji_comparison_view(){
        let l=["今日の青空","明日の白い雲","小さな星の光"];
        let p=[piece(l[0],12.),piece(l[1],16.),piece(l[2],21.)];
        let old=[cue(2.),cue(6.),cue(11.)];
        assert!(propose(&l,&old,&p,30.).is_ok());
        // The production caller's comparison-only transliteration produces
        // this representation; user-visible original strings are untouched.
        let r=["kyou no aozora","ashita no shiroi kumo","chiisana hoshi no hikari"];
        let rp=[piece(r[0],12.),piece(r[1],16.),piece(r[2],21.)];
        assert!(propose(&r,&old,&rp,30.).is_ok());
    }
    #[test]
    fn untimed_valid_text_requires_complete_evidence(){
        let l=["first clear line","second clear line","third clear line","fourth clear line"];
        let p=[piece(l[0],11.),piece(l[1],15.),piece(l[2],21.),piece(l[3],25.)];
        let plain=[Timing{start:None,end:None};4];
        let (t,e)=propose(&l,&plain,&p,31.).unwrap();
        assert_eq!(e.anchors,4);assert_eq!(t[0].start,Some(11.));assert_eq!(t[3].start,Some(25.));
        assert!(propose(&l,&plain,&p[..2],31.).is_err());
        assert!(propose(&l,&plain,&p[1..],31.).is_err());
        assert!(plain.iter().all(|c|c.start.is_none()));
    }
    #[test]
    fn gap_boundaries_preserved_and_no_interpolation_across_blank(){
        let l=["first clear line","","second clear line","third clear line","fourth clear line"];
        let p=[piece(l[0],11.),piece(l[2],17.),piece(l[3],21.),piece(l[4],25.)];
        let old=[Timing{start:Some(1.),end:Some(3.)},Timing{start:Some(3.),end:None},cue(7.),cue(11.),cue(15.)];
        let (t,_)=propose(&l,&old,&p,32.).unwrap();
        assert_eq!(t[0].end,Some(13.));assert_eq!(t[1].start,Some(13.));assert_eq!(t[2].start,Some(17.));
        // Contradictory local shifts cannot justify moving an explicit gap.
        let divergent=[piece(l[0],11.),piece(l[2],20.),piece(l[3],24.),piece(l[4],28.)];
        assert!(propose(&l,&old,&divergent,35.).is_err());
        let plain=[Timing{start:None,end:None};5];
        let missing=[piece(l[0],11.),piece(l[3],21.),piece(l[4],25.)];
        assert!(propose(&l,&plain,&missing,32.).is_err());
        // The second line appears inside a long recognized segment, but
        // its true onset within that span is unknown: do not fabricate it.
        let joined=[Piece{text:format!("{} {}",l[0],l[2]),start:11.,end:20.},
            piece(l[3],21.),piece(l[4],25.)];
        assert!(propose(&l,&plain,&joined,32.).is_err());
    }
    #[test]
    fn duration_and_order_guard(){
        let l=["first clear line","second clear line","third clear line"];
        let p=[piece(l[0],11.),piece(l[1],15.),piece(l[2],21.)];
        let old=[cue(1.),cue(5.),cue(11.)];
        assert!(propose(&l,&old,&p,20.).is_err());
        assert!(propose(&l,&old,&[piece(l[2],1.),piece(l[1],5.),piece(l[0],10.)],20.).is_err());
        assert!(!korean_markers(["the moon and you with me"].into_iter()));
    }
}
