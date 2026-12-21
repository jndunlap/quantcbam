//! Checked arithmetic at the boundary of the account machine's counts.
use crate::{Reason, Rejected};

pub(crate) const OVERFLOW: Rejected = Rejected(Reason::Overflow);

/// Adds `amount` to `field`, or refuses if the count would leave `u64`.
pub(crate) fn increase(field: &mut u64, amount: u64) -> Result<(), Rejected> {
    *field = field.checked_add(amount).ok_or(OVERFLOW)?;
    Ok(())
}
