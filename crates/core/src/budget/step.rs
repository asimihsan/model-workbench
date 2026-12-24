// This executable body is also expanded inside the Verus contract.
macro_rules! charge_step {
    ($work:expr, $limit:expr) => {{
        let work: u64 = $work;
        let limit: Option<u64> = $limit;
        if matches!(limit, Some(maximum) if work >= maximum) {
            (false, work)
        } else if work == u64::MAX {
            (true, work)
        } else {
            (true, work + 1)
        }
    }};
}
pub(crate) use charge_step;
