//! Per-operation memory accounting. There is no mutable global budget:
 //! only a user-triggered single-track alignment owns the larger allowance.
pub const MIB:usize=1024*1024;
pub const DEFAULT_LIMIT:usize=148*MIB;
pub const SYNC_LIMIT:usize=300*MIB;
pub const START_FREE:usize=1024*MIB;
pub const SYNC_FREE_FLOOR:usize=512*MIB;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BudgetStop { RamLimit, SystemLow, MeasurementUnavailable }
#[derive(Debug)]
pub struct WorkBudget {
    limit:usize,
    explicit_sync:bool,
    peak:usize,
}
impl WorkBudget {
    pub fn standard()->Self {
        Self {limit:DEFAULT_LIMIT,explicit_sync:false,peak:0}
    }
    pub fn for_sync(available:Option<usize>)->Result<Self,BudgetStop> {
        match available {
            Some(bytes) if bytes>=START_FREE=>Ok(Self{limit:SYNC_LIMIT,explicit_sync:true,peak:0}),
            Some(_)=>Err(BudgetStop::SystemLow),
            None=>Err(BudgetStop::MeasurementUnavailable),
        }
    }
    pub fn limit(&self)->usize {self.limit}
    pub fn peak(&self)->usize {self.peak}
    pub fn explicit_sync(&self)->bool {self.explicit_sync}
    pub fn observe(&mut self,total:Option<usize>,available:Option<usize>)->Result<(),BudgetStop> {
        if let Some(total)=total {
            self.peak=self.peak.max(total);
            if total>self.limit {return Err(BudgetStop::RamLimit)}
        } else if self.explicit_sync {
            return Err(BudgetStop::MeasurementUnavailable);
        }
        if self.explicit_sync {
            match available {
                Some(n) if n>=SYNC_FREE_FLOOR=>(),
                Some(_)=>return Err(BudgetStop::SystemLow),
                None=>return Err(BudgetStop::MeasurementUnavailable),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn scope_is_single_explicit_sync_not_global() {
        let mut normal=WorkBudget::standard();
        assert_eq!(normal.limit(),148*MIB);
        assert_eq!(normal.observe(Some(149*MIB),Some(8*1024*MIB)),Err(BudgetStop::RamLimit));
        {
            let mut one=WorkBudget::for_sync(Some(8*1024*MIB)).unwrap();
            assert_eq!(one.limit(),300*MIB);
            assert!(one.observe(Some(230*MIB),Some(2*1024*MIB)).is_ok());
            assert_eq!(one.peak(),230*MIB);
            assert_eq!(one.observe(Some(301*MIB),Some(2*1024*MIB)),Err(BudgetStop::RamLimit));
        }
        assert_eq!(WorkBudget::standard().limit(),148*MIB);
    }
    #[test] fn free_memory_guard_rejects_low_or_unknown_capacity() {
        assert!(matches!(WorkBudget::for_sync(Some(START_FREE-1)),Err(BudgetStop::SystemLow)));
        assert!(matches!(WorkBudget::for_sync(None),Err(BudgetStop::MeasurementUnavailable)));
        let mut one=WorkBudget::for_sync(Some(START_FREE)).unwrap();
        assert_eq!(one.observe(Some(200*MIB),Some(SYNC_FREE_FLOOR-1)),Err(BudgetStop::SystemLow));
        assert_eq!(one.observe(None,Some(START_FREE)),Err(BudgetStop::MeasurementUnavailable));
        assert_eq!(one.observe(Some(200*MIB),None),Err(BudgetStop::MeasurementUnavailable));
        assert!(one.observe(Some(300*MIB),Some(START_FREE)).is_ok());
    }
}
