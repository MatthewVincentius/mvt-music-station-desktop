/// Safe reuse of timestamps across a text-only editor save. No lyrics or
/// timestamps are constructed here. Compare normalized signatures only.
fn distance(a:&str,b:&str)->usize {
    let a:Vec<_>=a.chars().collect();let b:Vec<_>=b.chars().collect();
    if a.len()>240||b.len()>240{return usize::MAX/4}
    let mut row:Vec<_>=(0..=b.len()).collect();
    for (i,x) in a.iter().enumerate(){
        let mut diag=row[0];row[0]=i+1;
        for (j,y) in b.iter().enumerate(){
            let old=row[j+1];
            row[j+1]=(diag+usize::from(x!=y)).min(row[j]+1).min(old+1);
            diag=old;
        }
    }
    row[b.len()]
}
fn similar(a:&str,b:&str)->bool {
    if a==b{return !a.is_empty()}
    let n=a.chars().count().max(b.chars().count());
    n>=6&&distance(a,b)<=n/3
}
pub(crate) fn same_order(before:&[String],after:&[String])->bool {
    if before.is_empty()||after.is_empty()||before.len()>800||after.len()>800{return false}
    if before.len()==after.len() {
        // Even similar lines must not carry timestamps when exact unique
        // phrases moved to another row.
        if before.iter().enumerate().any(|(i,a)|{
            before.iter().filter(|x|*x==a).count()==1 &&
            after.iter().filter(|x|*x==a).count()==1 &&
            after.get(i)!=Some(a)
        }) {return false}
        let comparable:Vec<_>=before.iter().zip(after).map(|(a,b)|similar(a,b)).collect();
        let yes=comparable.iter().filter(|&&x|x).count();
        if yes==before.len(){return true}
        // A single substantially edited cue may keep its timeline only if
        // surrounded by verified neighboring cues. A full replacement or
        // reordered list is never treated as the same timing by line count.
        return comparable.len()>=4&&yes*4>=comparable.len()*3
            &&comparable.first()==Some(&true)&&comparable.last()==Some(&true)
            &&comparable.windows(2).all(|w|w[0]||w[1]);
    }
    // Preserve exact splits with unchanged normalized text. Ambiguous merges
    // and arbitrary redistribution across unlike lines remain unsynced.
    let mut cursor=0usize;let mut direct=0usize;
    for a in before {
        let mut combined=String::new();let mut matched=false;
        for end in cursor..after.len().min(cursor+3) {
            combined.push_str(&after[end]);
            if combined==*a {
                if end==cursor{direct+=1;}
                cursor=end+1;matched=true;break
            }
            if !a.starts_with(&combined){break}
        }
        if !matched{return false}
    }
    cursor==after.len()&&direct>=2
}
pub(crate) fn controls_available(synced:bool,has_timed_text:bool)->bool {
    synced&&has_timed_text
}
#[cfg(test)]
mod tests {
    use super::*;
    fn seq(s:&[&str])->Vec<String>{s.iter().map(|s|s.to_string()).collect()}
    #[test]
    fn edits_preserve_unchanged_context_and_reject_full_replacement(){
        let a=seq(&["firstclearsentence","secondclearsentence","thirdclearsentence","fourthclearsentence"]);
        assert!(same_order(&a,&seq(&["firstclearsentence","secondeditedsentence","thirdclearsentence","fourthclearsentence"])));
        assert!(!same_order(&a,&seq(&["unrelatedwords","anotherdifferentline","entirelynewtext","somethingnew"])));
        assert!(!same_order(&a,&seq(&["fourthclearsentence","thirdclearsentence","secondclearsentence","firstclearsentence"])));
    }
    #[test]
    fn exact_split_preserves_two_adjacent_anchors(){
        let a=seq(&["onetwo","three","four"]);
        assert!(same_order(&a,&seq(&["one","two","three","four"])));
        assert!(!same_order(&a,&seq(&["one","garbage","three","four"])));
        assert!(!same_order(&a,&seq(&["onetwo","threefour"])));
    }
    #[test]
    fn controls_only_when_valid_timing_exists(){
        assert!(controls_available(true,true)); // blank separators irrelevant
        assert!(!controls_available(false,true)); // unverified external timing
        assert!(!controls_available(true,false)); // no timed lyric
        assert!(!controls_available(false,false)); // ordinary plain text
    }
}
