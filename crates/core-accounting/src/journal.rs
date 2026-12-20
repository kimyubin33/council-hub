use crate::Error;
use core_types::{AccountId, ExpenseId, Money};
use std::collections::BTreeMap;
use time::{Date, Month};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub account: AccountId,
    pub debit: Money,
    pub credit: Money,
}

impl Line {
    pub fn debit(account: AccountId, amount: Money) -> Self {
        Self {
            account,
            debit: amount,
            credit: Money::ZERO,
        }
    }

    pub fn credit(account: AccountId, amount: Money) -> Self {
        Self {
            account,
            debit: Money::ZERO,
            credit: amount,
        }
    }
}

/// Balanced contents of one entry, before sequence allocation and hashing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    date: Date,
    lines: Vec<Line>,
}

impl Entry {
    pub fn checked(date: Date, lines: Vec<Line>, closed: &[(i32, Month)]) -> Result<Self, Error> {
        if closed.contains(&(date.year(), date.month())) {
            return Err(Error::ClosedPeriod);
        }
        validate_lines(lines.iter().copied())?;
        Ok(Self { date, lines })
    }

    /// The validated lines cannot be edited or removed in place.
    ///
    /// ```compile_fail
    /// use core_accounting::Entry;
    /// fn overwrite(e: &mut Entry) { e.lines()[0].credit = e.lines()[0].debit; }
    /// ```
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }
}

pub(crate) fn validate_lines(lines: impl Iterator<Item = Line>) -> Result<(), Error> {
    let (mut debit, mut credit) = (Money::ZERO, Money::ZERO);
    for line in lines {
        if (line.debit == Money::ZERO) == (line.credit == Money::ZERO) {
            return Err(Error::InvalidEntry);
        }
        debit = debit.checked_add(line.debit).map_err(|_| Error::Overflow)?;
        credit = credit
            .checked_add(line.credit)
            .map_err(|_| Error::Overflow)?;
    }
    if debit == Money::ZERO || debit != credit {
        return Err(Error::InvalidEntry);
    }
    Ok(())
}

/// Debit-positive balance through the end of the given Seoul calendar day.
pub fn balance_at(entries: &[Entry], account: AccountId, through: Date) -> i128 {
    entries
        .iter()
        .filter(|entry| entry.date <= through)
        .flat_map(Entry::lines)
        .filter(|line| line.account == account)
        .map(|line| i128::from(line.debit.won()) - i128::from(line.credit.won()))
        .sum()
}

#[derive(Debug)]
enum Allocation {
    Reserved { original: Money, limit: Money },
    Spent(Money),
    Reversed,
}

/// One budget line. Reload under the line lock before applying final approval.
#[derive(Debug)]
pub struct BudgetLine {
    assigned: Money,
    available: Money,
    spent: Money,
    reserved: Money,
    allocations: BTreeMap<ExpenseId, Allocation>,
}

impl BudgetLine {
    pub fn new(assigned: Money) -> Self {
        Self {
            assigned,
            available: assigned,
            spent: Money::ZERO,
            reserved: Money::ZERO,
            allocations: BTreeMap::new(),
        }
    }

    pub fn assigned(&self) -> Money {
        self.assigned
    }
    pub fn reserved(&self) -> Money {
        self.reserved
    }
    pub fn available(&self) -> Money {
        self.available
    }
    pub fn spent(&self) -> Money {
        self.spent
    }

    pub fn check_available(&self, requested: Money) -> Result<(), Error> {
        if requested == Money::ZERO {
            return Err(Error::InvalidDetails);
        }
        if requested > self.available {
            return Err(Error::OverBudget);
        }
        Ok(())
    }

    pub fn reserve(&mut self, id: ExpenseId, approved: Money) -> Result<(), Error> {
        if self.allocations.contains_key(&id) {
            return Err(Error::Duplicate);
        }
        self.hold(id, approved, approved, approved)
    }

    pub(crate) fn increase(&mut self, id: ExpenseId, extra: Money) -> Result<(), Error> {
        let Some(Allocation::Reserved { original, limit }) = self.allocations.get(&id) else {
            return Err(Error::NotReserved);
        };
        let raised = limit.checked_add(extra).map_err(|_| Error::Overflow)?;
        self.hold(id, *original, raised, extra)
    }

    fn hold(
        &mut self,
        id: ExpenseId,
        original: Money,
        limit: Money,
        added: Money,
    ) -> Result<(), Error> {
        self.check_available(added)?;
        let reserved = self
            .reserved
            .checked_add(added)
            .map_err(|_| Error::Overflow)?;
        self.apply(
            id,
            Allocation::Reserved { original, limit },
            reserved,
            self.spent,
        )
    }

    // Compute all derived amounts first. A rejected operation must leave
    // the allocation, reserved amount and running totals in sync.
    fn apply(
        &mut self,
        id: ExpenseId,
        state: Allocation,
        reserved: Money,
        spent: Money,
    ) -> Result<(), Error> {
        let available = self
            .assigned
            .checked_sub(spent)
            .and_then(|balance| balance.checked_sub(reserved))
            .map_err(|_| Error::OverBudget)?;
        self.allocations.insert(id, state);
        self.reserved = reserved;
        self.available = available;
        self.spent = spent;
        Ok(())
    }

    pub fn settle(&mut self, id: ExpenseId, actual: Money, reason: &str) -> Result<(), Error> {
        let Some(Allocation::Reserved { original, limit }) = self.allocations.get(&id) else {
            return Err(Error::NotReserved);
        };
        if actual == Money::ZERO {
            return Err(Error::InvalidDetails);
        }
        if *original != actual && reason.trim().is_empty() {
            return Err(Error::ReasonRequired);
        }
        if actual > *limit {
            return Err(Error::ExtraApprovalRequired);
        }
        let reserved = self
            .reserved
            .checked_sub(*limit)
            .map_err(|_| Error::NotReserved)?;
        let spent = self
            .spent
            .checked_add(actual)
            .map_err(|_| Error::Overflow)?;
        self.apply(id, Allocation::Spent(actual), reserved, spent)
    }

    pub(crate) fn reverse(&mut self, id: ExpenseId) -> Result<(), Error> {
        let Some(Allocation::Spent(actual)) = self.allocations.get(&id) else {
            return Err(Error::InvalidReversal);
        };
        let spent = self
            .spent
            .checked_sub(*actual)
            .map_err(|_| Error::InvalidReversal)?;
        self.apply(id, Allocation::Reversed, self.reserved, spent)
    }
}
