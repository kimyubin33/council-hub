//! Printable inventory data and checks on the contents of a preservation bundle.
//! Randomness, rendering and long-term storage belong to the server.
use crate::{ApprovalRef, Error, Receipt};
use core_approval::Delegations;
use core_types::{
    DocumentVersionId, FileVersionId, Member, Money, OrgId, ReceiptId, Role, TermId, UserId,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct InventoryRow {
    pub id: ReceiptId,
    pub number: String,
    pub amount: Money,
}

#[derive(Debug)]
pub struct Binder {
    scope: (OrgId, TermId),
    volume: u32,
    location: String,
    rows: Vec<InventoryRow>,
}

impl Binder {
    pub fn index(
        term: TermId,
        volume: u32,
        location: &str,
        receipts: &[Receipt],
    ) -> Result<Self, Error> {
        let scope = receipts.first().ok_or(Error::MissingOriginal)?.scope();
        if volume == 0 || scope.1 != term {
            return Err(Error::InvalidDetails);
        }
        let mut sorted = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for r in receipts {
            if r.scope() != scope || r.location() != Some(location) {
                return Err(Error::MissingLocation);
            }
            if !seen.insert(r.id())
                || sorted
                    .insert(
                        r.sort_key(),
                        InventoryRow {
                            id: r.id(),
                            number: r.number(),
                            amount: r.verified_amount()?,
                        },
                    )
                    .is_some()
            {
                return Err(Error::Duplicate);
            }
        }
        Ok(Self {
            scope,
            volume,
            location: location.to_owned(),
            rows: sorted.into_values().collect(),
        })
    }

    pub fn rows(&self) -> &[InventoryRow] {
        &self.rows
    }
    pub fn volume(&self) -> u32 {
        self.volume
    }
    pub fn location(&self) -> &str {
        &self.location
    }
    pub fn term(&self) -> TermId {
        self.scope.1
    }
    pub fn range(&self) -> Option<(&str, &str)> {
        Some((&self.rows.first()?.number, &self.rows.last()?.number))
    }

    /// Draw without replacement. The server supplies a uniform index in 0..len.
    pub fn sample(
        &self,
        book: &Delegations,
        actor: &Member,
        count: usize,
        mut draw: impl FnMut(usize) -> usize,
    ) -> Result<Inspection, Error> {
        if book.check_member(actor).is_err()
            || self.scope != (actor.org_id, actor.term_id)
            || !matches!(actor.role, Role::President | Role::VicePresident)
        {
            return Err(Error::Forbidden);
        }
        if count == 0 || count > self.rows.len() {
            return Err(Error::InvalidSample);
        }
        let mut pool: Vec<_> = self.rows.iter().map(|row| row.id).collect();
        let mut selected = Vec::with_capacity(count);
        for _ in 0..count {
            let i = draw(pool.len());
            if i >= pool.len() {
                return Err(Error::InvalidSample);
            }
            selected.push(pool.swap_remove(i));
        }
        Ok(Inspection {
            scope: self.scope,
            selected,
            results: BTreeMap::new(),
        })
    }
}

#[derive(Debug)]
pub struct Inspection {
    scope: (OrgId, TermId),
    selected: Vec<ReceiptId>,
    results: BTreeMap<ReceiptId, (UserId, bool)>,
}

impl Inspection {
    pub fn selected(&self) -> &[ReceiptId] {
        &self.selected
    }
    pub fn result(&self, id: ReceiptId) -> Option<bool> {
        self.results.get(&id).map(|(_, result)| *result)
    }
    pub fn checked_by(&self, id: ReceiptId) -> Option<UserId> {
        self.results.get(&id).map(|(actor, _)| *actor)
    }

    pub fn record(
        &mut self,
        book: &Delegations,
        actor: &Member,
        id: ReceiptId,
        matches: bool,
    ) -> Result<(), Error> {
        if book.check_member(actor).is_err()
            || self.scope != (actor.org_id, actor.term_id)
            || !matches!(actor.role, Role::President | Role::VicePresident)
        {
            return Err(Error::Forbidden);
        }
        if !self.selected.contains(&id) {
            return Err(Error::InvalidSample);
        }
        if self.results.contains_key(&id) {
            return Err(Error::AlreadyReviewed);
        }
        self.results.insert(id, (actor.user_id, matches));
        Ok(())
    }
}

#[derive(Debug, Copy, Clone, Ord, PartialOrd, PartialEq, Eq)]
pub enum ArchiveItem {
    LedgerCsv,
    ClosingPdf,
    ApprovalPdf(DocumentVersionId),
    OriginalFile(FileVersionId),
}

#[derive(Debug, Default, Clone)]
pub struct Manifest(BTreeMap<ArchiveItem, [u8; 32]>);

impl Manifest {
    pub fn add(&mut self, item: ArchiveItem, bytes: &[u8]) -> Result<(), Error> {
        if bytes.is_empty() {
            return Err(Error::IncompleteArchive);
        }
        if self.0.contains_key(&item) {
            return Err(Error::Duplicate);
        }
        self.0.insert(item, Sha256::digest(bytes).into());
        Ok(())
    }

    pub fn digests(&self) -> &BTreeMap<ArchiveItem, [u8; 32]> {
        &self.0
    }

    /// Verify coverage against the server's expected documents, including loss reports.
    pub fn check(&self, receipts: &[Receipt], approvals: &[ApprovalRef]) -> Result<(), Error> {
        use ArchiveItem::*;
        if !self.0.contains_key(&LedgerCsv) || !self.0.contains_key(&ClosingPdf) {
            return Err(Error::IncompleteArchive);
        }
        let losses = receipts
            .iter()
            .filter_map(Receipt::loss)
            .map(|l| l.approval);
        for approval in approvals.iter().copied().chain(losses) {
            if !self.0.contains_key(&ApprovalPdf(approval.target.version)) {
                return Err(Error::IncompleteArchive);
            }
        }
        for r in receipts {
            r.verified_amount()?;
            if self.0.get(&OriginalFile(r.file())) != Some(&r.digest()) {
                return Err(Error::IncompleteArchive);
            }
        }
        Ok(())
    }

    /// Check evidence against the binders actually handed over. Lost originals
    /// are accounted for by the approved report in the electronic archive.
    pub fn handover(
        &self,
        receipts: &[Receipt],
        approvals: &[ApprovalRef],
        binders: &[Binder],
    ) -> Result<(), Error> {
        self.check(receipts, approvals)?;
        let mut index = BTreeMap::new();
        for binder in binders {
            for row in binder.rows() {
                if index
                    .insert(row.id, (binder.scope, binder.location(), row))
                    .is_some()
                {
                    return Err(Error::Duplicate);
                }
            }
        }
        for r in receipts.iter().filter(|r| r.loss().is_none()) {
            let Some((scope, location, row)) = index.get(&r.id()) else {
                return Err(Error::IncompleteArchive);
            };
            if *scope != r.scope()
                || Some(*location) != r.location()
                || row.number != r.number()
                || row.amount != r.verified_amount()?
            {
                return Err(Error::IncompleteArchive);
            }
        }
        Ok(())
    }
}
