//! Term-scoped deputy appointments. Time is supplied by the caller in UTC seconds.
//! The server must refresh the full active roster and advance time before each command.
use core_types::{DelegationId, DepartmentId, DocumentId, Member, OrgId, Role, TermId, UserId};
use std::collections::BTreeMap;

use crate::{ApprovalError as Error, Document, DocumentStatus, ReviewTarget};

const DAY: u64 = 86_400;

#[derive(Debug, Copy, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Matter {
    Ordinary,
    RoleChange,
    ApprovalRuleChange,
    SettingsChange,
    RegulationAmendment,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum WaitStatus {
    Waiting,
    ReminderDue,
    ConsentAvailable,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EndReason {
    Expired,
    Returned,
    RequestClosed,
    MembershipChanged,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DelegationStatus {
    Collecting,
    Scheduled,
    Active,
    Ended(EndReason),
}

use DelegationStatus::{Active, Collecting, Ended, Scheduled};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum DelegationEventKind {
    Started,
    Ended(EndReason),
}

/// Produced once at each effective boundary for the future audit log and plaza notice.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct DelegationEvent {
    pub id: DelegationId,
    pub kind: DelegationEventKind,
    pub at: u64,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DelegationMark {
    pub id: DelegationId,
    pub absent: UserId,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Delegation {
    pub id: DelegationId,
    pub absent: UserId,
    pub office: Role,
    pub delegate: UserId,
    pub proposed_by: UserId,
    pub proposed_at: u64,
    pub source: Option<(DocumentId, ReviewTarget)>,
    pub required_leads: usize,
    pub consents: BTreeMap<UserId, u64>,
    pub starts_at: u64,
    pub ends_at: u64,
    pub ended_at: Option<u64>,
    pub status: DelegationStatus,
}

impl Delegation {
    fn start(&mut self, events: &mut Vec<DelegationEvent>) {
        self.status = Active;
        events.push(DelegationEvent {
            id: self.id,
            kind: DelegationEventKind::Started,
            at: self.starts_at,
        });
    }

    fn end(&mut self, at: u64, reason: EndReason, events: &mut Vec<DelegationEvent>) {
        if self.status == Active {
            events.push(DelegationEvent {
                id: self.id,
                kind: DelegationEventKind::Ended(reason),
                at,
            });
        }
        self.status = Ended(reason);
        self.ended_at = Some(at);
    }
}

type Roster = BTreeMap<UserId, (Role, Option<DepartmentId>)>;

/// One timeline for the entire term, including pending proposals and prior mandates.
#[derive(Debug)]
pub struct Delegations {
    org: OrgId,
    term: TermId,
    now: u64,
    reminder_after: u64,
    consent_after: u64,
    members: Roster,
    roster_loaded: bool,
    entries: Vec<Delegation>,
    events: Vec<DelegationEvent>,
}

fn officer(role: Role) -> bool {
    matches!(role, Role::President | Role::VicePresident)
}

fn lead(role: Role) -> bool {
    matches!(role, Role::Treasurer | Role::DeptLead)
}

impl Delegations {
    pub fn new(org: OrgId, term: TermId, now: u64) -> Self {
        Self {
            org,
            term,
            now,
            reminder_after: 3 * DAY,
            consent_after: 7 * DAY,
            members: Roster::new(),
            roster_loaded: false,
            entries: Vec::new(),
            events: Vec::new(),
        }
    }

    /// Load the term's ratified settings before opening a proposal.
    pub fn with_delays(mut self, reminder_after: u64, consent_after: u64) -> Result<Self, Error> {
        if !self.entries.is_empty() || reminder_after == 0 || reminder_after >= consent_after {
            return Err(Error::InvalidPeriod);
        }
        self.reminder_after = reminder_after;
        self.consent_after = consent_after;
        Ok(self)
    }

    pub fn now(&self) -> u64 {
        self.now
    }

    pub fn reminder_due(&self, requested_at: u64) -> bool {
        self.now.saturating_sub(requested_at) >= self.reminder_after
    }
    /// Load a trusted term snapshot before advancing time and replacing the roster.
    pub fn restore(
        org: OrgId,
        term: TermId,
        at: u64,
        roster: &[Member],
        mut entries: Vec<Delegation>,
    ) -> Result<Self, Error> {
        let mut book = Self::new(org, term, at);
        book.replace_roster(roster)?;
        entries.sort_by_key(|d| d.starts_at);
        book.entries = entries;
        Ok(book)
    }

    pub fn entries(&self) -> &[Delegation] {
        &self.entries
    }

    /// Only the principal can recall a mandate or cancel a future appointment.
    pub fn recall(&mut self, id: DelegationId, actor: &Member) -> Result<(), Error> {
        self.check_member(actor)?;
        let entry = self
            .entries
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or(Error::InactiveDelegation)?;
        if entry.absent != actor.user_id {
            return Err(Error::Forbidden);
        }
        if matches!(entry.status, Ended(_)) {
            return Err(Error::InactiveDelegation);
        }
        entry.end(self.now, EndReason::Returned, &mut self.events);
        Ok(())
    }
    pub fn get(&self, id: DelegationId) -> Option<&Delegation> {
        self.entries.iter().find(|d| d.id == id)
    }

    pub fn active(&self) -> Option<&Delegation> {
        self.entries.iter().find(|d| d.status == Active)
    }

    pub fn drain_events(&mut self) -> Vec<DelegationEvent> {
        std::mem::take(&mut self.events)
    }

    pub(crate) fn check_scope(&self, org: OrgId, term: TermId) -> Result<(), Error> {
        if self.org != org || self.term != term {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    /// Require a current, non-archived member in the server-loaded roster.
    pub fn check_member(&self, actor: &Member) -> Result<(), Error> {
        self.check_scope(actor.org_id, actor.term_id)?;
        if actor.archived
            || self.members.get(&actor.user_id) != Some(&(actor.role, actor.department_id))
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    /// Ordinary review accepts server-resolved actors until a roster has been
    /// supplied. Even an empty replacement is authoritative after that point.
    pub(crate) fn check_actor(&self, actor: &Member) -> Result<(), Error> {
        if self.roster_loaded {
            self.check_member(actor)?;
        }
        Ok(())
    }

    /// Count each current lead once. A changed electorate must vote again.
    pub fn replace_roster(&mut self, members: &[Member]) -> Result<(), Error> {
        let mut next = Roster::new();
        for m in members {
            if self.check_scope(m.org_id, m.term_id).is_err()
                || m.archived
                || lead(m.role) != m.department_id.is_some()
                || (officer(m.role) && next.values().any(|(role, _)| *role == m.role))
                || next.insert(m.user_id, (m.role, m.department_id)).is_some()
            {
                return Err(Error::InvalidRoster);
            }
        }
        self.roster_loaded = true;
        if next == self.members {
            return Ok(());
        }
        let electorate_changed = !self
            .members
            .iter()
            .filter(|(_, (role, _))| lead(*role) || officer(*role))
            .eq(next
                .iter()
                .filter(|(_, (role, _))| lead(*role) || officer(*role)));
        for entry in &mut self.entries {
            if matches!(entry.status, Ended(_)) {
                continue;
            }
            if (entry.status == Collecting && electorate_changed)
                || next.get(&entry.absent) != self.members.get(&entry.absent)
                || next.get(&entry.delegate) != self.members.get(&entry.delegate)
            {
                entry.end(self.now, EndReason::MembershipChanged, &mut self.events);
            }
        }
        self.members = next;
        Ok(())
    }

    /// Intervals are [start,end). Never restore a mandate by moving time backwards.
    pub fn advance_to(&mut self, now: u64) -> Result<(), Error> {
        if now < self.now {
            return Err(Error::ClockReversed);
        }
        self.now = now;
        for entry in &mut self.entries {
            if matches!(entry.status, Ended(_)) {
                continue;
            }
            if entry.status == Scheduled && now >= entry.starts_at {
                entry.start(&mut self.events);
            }
            if now >= entry.ends_at {
                entry.end(entry.ends_at, EndReason::Expired, &mut self.events);
            }
        }
        Ok(())
    }

    /// Call after full authentication, including the second factor.
    pub fn on_login(&mut self, actor: &Member) -> Result<(), Error> {
        self.check_member(actor)?;
        for entry in &mut self.entries {
            if entry.absent == actor.user_id && matches!(entry.status, Active | Collecting) {
                entry.end(self.now, EndReason::Returned, &mut self.events);
            }
        }
        Ok(())
    }

    pub fn require_allowed(&self, matter: Matter) -> Result<(), Error> {
        if matter != Matter::Ordinary && self.active().is_some() {
            return Err(Error::Suspended);
        }
        Ok(())
    }

    pub fn can_post_ledger(&self, actor: &Member, approved_this_expense: bool) -> bool {
        self.check_member(actor).is_ok()
            && actor.can_post_ledger(
                self.active().is_some_and(|d| d.delegate == actor.user_id),
                approved_this_expense,
            )
    }

    pub(crate) fn authority(&self, id: DelegationId, actor: &Member) -> Result<&Delegation, Error> {
        let entry = self
            .active()
            .filter(|d| d.id == id)
            .ok_or(Error::InactiveDelegation)?;
        self.check_member(actor)?;
        if actor.user_id != entry.delegate || actor.role != Role::Treasurer {
            return Err(Error::Forbidden);
        }
        Ok(entry)
    }

    fn validate(
        &self,
        id: DelegationId,
        absent: &Member,
        delegate: &Member,
        start: u64,
        end: u64,
    ) -> Result<(), Error> {
        self.check_member(absent)?;
        self.check_member(delegate)?;
        if !officer(absent.role) || delegate.role != Role::Treasurer {
            return Err(Error::Forbidden);
        }
        if start < self.now || end <= start {
            return Err(Error::InvalidPeriod);
        }
        if self.get(id).is_some() {
            return Err(Error::DuplicateDelegation);
        }
        // Leave the other treasurer available for the ledger.
        if self
            .entries
            .iter()
            .any(|d| !matches!(d.status, Ended(_)) && start < d.ends_at && d.starts_at < end)
        {
            return Err(Error::OverlappingDelegation);
        }
        Ok(())
    }

    /// The authenticating officer can nominate a substitute only for their own office.
    pub fn schedule(
        &mut self,
        id: DelegationId,
        actor: &Member,
        delegate: &Member,
        start: u64,
        end: u64,
    ) -> Result<(), Error> {
        self.validate(id, actor, delegate, start, end)?;
        let mut entry = Delegation {
            id,
            absent: actor.user_id,
            office: actor.role,
            delegate: delegate.user_id,
            proposed_by: actor.user_id,
            proposed_at: self.now,
            source: None,
            required_leads: 0,
            consents: BTreeMap::new(),
            starts_at: start,
            ends_at: end,
            ended_at: None,
            status: Scheduled,
        };
        if start == self.now {
            entry.start(&mut self.events);
        }
        self.entries.push(entry);
        self.entries.sort_by_key(|d| d.starts_at);
        Ok(())
    }
    pub fn wait_status(&self, doc: &Document, absent: &Member) -> Result<WaitStatus, Error> {
        self.check_member(absent)?;
        if !officer(absent.role) {
            return Err(Error::Forbidden);
        }
        let review = &doc.versions().last().ok_or(Error::WrongState)?.review;
        doc.pending_for(self, absent, review.target, false)?;
        let elapsed = self
            .now
            .checked_sub(review.requested_at)
            .ok_or(Error::ClockReversed)?;
        Ok(if elapsed >= self.consent_after {
            WaitStatus::ConsentAvailable
        } else if self.reminder_due(review.requested_at) {
            WaitStatus::ReminderDue
        } else {
            WaitStatus::Waiting
        })
    }

    /// Filing a proposal is not consent. The unanswered request identifies
    /// the office, exact version and review round whose deadline elapsed.
    pub fn propose(
        &mut self,
        id: DelegationId,
        proposer: &Member,
        absent: &Member,
        delegate: &Member,
        doc: &Document,
        end: u64,
    ) -> Result<(), Error> {
        self.validate(id, absent, delegate, self.now, end)?;
        self.check_member(proposer)?;
        if proposer.user_id == absent.user_id
            || proposer.user_id == delegate.user_id
            || !(officer(proposer.role) || lead(proposer.role))
        {
            return Err(Error::Forbidden);
        }
        if self.wait_status(doc, absent)? != WaitStatus::ConsentAvailable {
            return Err(Error::TooEarly);
        }
        let target = doc
            .versions()
            .last()
            .ok_or(Error::WrongState)?
            .review
            .target;
        let head_count = self
            .members
            .values()
            .filter(|(role, _)| lead(*role))
            .count();
        self.entries.push(Delegation {
            id,
            absent: absent.user_id,
            office: absent.role,
            delegate: delegate.user_id,
            proposed_by: proposer.user_id,
            proposed_at: self.now,
            source: Some((doc.id(), target)),
            required_leads: head_count / 2 + 1,
            consents: BTreeMap::new(),
            starts_at: self.now,
            ends_at: end,
            ended_at: None,
            status: Collecting,
        });
        self.entries.sort_by_key(|d| d.starts_at);
        Ok(())
    }

    pub fn consent(
        &mut self,
        id: DelegationId,
        voter: &Member,
        doc: &Document,
    ) -> Result<(), Error> {
        self.check_member(voter)?;
        let index = self
            .entries
            .iter()
            .position(|d| d.id == id && d.status == Collecting)
            .ok_or(Error::InactiveDelegation)?;
        let entry = &self.entries[index];
        if entry.absent == voter.user_id
            || entry.delegate == voter.user_id
            || !(officer(voter.role) || lead(voter.role))
        {
            return Err(Error::Forbidden);
        }
        let (document, target) = entry.source.ok_or(Error::WrongState)?;
        if doc.id() != document {
            return Err(Error::StaleReview);
        }
        let absent = Member {
            org_id: self.org,
            term_id: self.term,
            user_id: entry.absent,
            role: entry.office,
            department_id: None,
            archived: false,
        };
        doc.pending_for(self, &absent, target, false)?;
        if entry.consents.contains_key(&voter.user_id) {
            return Err(Error::DuplicateConsent);
        }
        let entry = &mut self.entries[index];
        entry.consents.insert(voter.user_id, self.now);
        let voters = entry.consents.keys().filter_map(|u| self.members.get(u));
        let has_officer = voters.clone().any(|(role, _)| officer(*role));
        let lead_votes = voters.filter(|(role, _)| lead(*role)).count();
        if has_officer && lead_votes >= entry.required_leads {
            entry.starts_at = self.now;
            entry.start(&mut self.events);
        }
        Ok(())
    }

    /// An answered, rejected or reassigned request can no longer justify
    /// collecting consents. An already granted appointment has its own lifetime.
    pub(crate) fn review_changed(&mut self, doc: &Document) {
        for entry in &mut self.entries {
            let Some((id, target)) = entry.source else {
                continue;
            };
            if entry.status != Collecting || id != doc.id() {
                continue;
            }
            let pending = doc.versions().last().is_some_and(|v| {
                v.review.target == target
                    && v.review.status() == DocumentStatus::InReview
                    && v.review.available(entry.office, entry.absent).is_ok()
            });
            if !pending {
                entry.end(self.now, EndReason::RequestClosed, &mut self.events);
            }
        }
    }
}
