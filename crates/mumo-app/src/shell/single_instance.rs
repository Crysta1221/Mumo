/// No-op single-instance guard on non-Windows targets.
pub(crate) struct SingleInstanceGuard;

/// Always succeeds on non-Windows targets.
pub(crate) fn acquire() -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}
